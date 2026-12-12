//! Top-level application: workspaces, explicit sync, UI and persistence.

use crate::chain_panel;
use crate::commands::{CommandPalette, GeometryImportFormat, StlEncoding};
use crate::design_panel::DesignPanel;
use crate::key_backup;
use crate::node_editor::NodeEditor;
use crate::state::Document;
use crate::sync::{
    build_push_chunk, compare_heads, next_page, Flow, HeadRelation, PageState, PushProgress,
    RemoteInfo, SyncClient, SyncEvent, DEFAULT_PROJECT_ID, DEFAULT_SERVER_URL,
};
use crate::util::{format_bytes, now_ms};
use crate::viewport::{self, ViewportEvent, ViewportPanel};
use crate::workspace::{
    AccessState, CameraMetadataV1, CatalogDurability, DeviceSettingsV1, PersistEvent, Persistence,
    RemoteAnchorV1, ViewMetadataV1, WorkspaceCatalogV1, WorkspaceSnapshotV1,
    CATALOG_FORMAT_VERSION, WORKSPACE_FORMAT_VERSION,
};
use crate::workspace_file::{LocalFile, LocalFileKind};
use mantis_chain::Identity;
use mantis_graph::NodeId;
use mantis_protocol::ProjectSummaryV1;
use std::collections::BTreeSet;

mod compact;
pub(crate) use compact::compact_layout;
use compact::CompactPane;

// Legacy eframe keys. They are read once to seed the new durable catalog and
// retained as a compatibility fallback for users upgrading from 0.1.
const K_NAME: &str = "mantis.identity.name";
const K_SECRET: &str = "mantis.identity.secret";
const K_URL: &str = "mantis.server.url";
const K_AUTO: &str = "mantis.server.auto_pull";

const REMOTE_CHECK_PERIOD: f64 = 3.0;
const AUTOSAVE_DEBOUNCE: f64 = 0.5;
const TOAST_SECS: f64 = 4.5;

struct Toast {
    text: String,
    error: bool,
    expires: f64,
}

#[derive(Default)]
struct KeyBackupDialog {
    open: bool,
    password: String,
    payload: String,
    error: String,
    generated_for: Option<String>,
}

#[derive(Default)]
struct WorkspaceTransferDialog {
    open: bool,
    payload: String,
    error: String,
}

/// Equality over small metadata and a durable-operation revision replaces
/// serializing every geometry/source archive on every animation frame.
#[derive(PartialEq)]
struct SaveStamp {
    active_id: String,
    workspaces: Vec<(String, u64)>,
    name: String,
    author: String,
    public_key: String,
    key_backup_confirmed: bool,
    revision: u64,
    head: String,
    pending: usize,
    recovery: usize,
    url: String,
    project: String,
    background_check: bool,
    remote_attached: bool,
    remote_confirmed: bool,
    remote_info: Option<RemoteInfo>,
    view: ViewMetadataV1,
}

#[derive(Default)]
struct SelectionHistory {
    current: BTreeSet<NodeId>,
    previous: BTreeSet<NodeId>,
}

impl SelectionHistory {
    fn record(&mut self, selection: &BTreeSet<NodeId>) {
        if self.current != *selection {
            let prior = std::mem::replace(&mut self.current, selection.clone());
            if !prior.is_empty() {
                self.previous = prior;
            }
        }
    }
}

pub struct MantisApp {
    doc: Document,
    #[cfg(target_arch = "wasm32")]
    checked_canvas: Option<(egui::Vec2, f32)>,
    editor: NodeEditor,
    commands: CommandPalette,
    design_panel: DesignPanel,
    compact_pane: CompactPane,
    show_model: bool,
    #[cfg(not(target_arch = "wasm32"))]
    cad_io: crate::cad_io::CadIo,
    show_inspector: bool,
    show_nodes: bool,
    facade: Option<crate::facade_panel::FacadeDraft>,
    #[cfg(not(target_arch = "wasm32"))]
    delivery: crate::delivery_panel::DeliveryPanel,
    export_obj_open: bool,
    #[cfg(not(target_arch = "wasm32"))]
    export_obj_path: String,
    export_obj_status: String,
    export_stl_open: bool,
    export_stl_encoding: StlEncoding,
    #[cfg(not(target_arch = "wasm32"))]
    export_stl_path: String,
    export_stl_status: String,
    viewport: ViewportPanel,
    sync: SyncClient,
    remote_attached: bool,
    remote_connection_confirmed: bool,
    remote_ahead: bool,
    adopting_remote: bool,
    push_progress: Option<PushProgress>,
    workspace_name: String,
    catalog: WorkspaceCatalogV1,
    persistence: Persistence,
    storage_ready: bool,
    storage_disabled: bool,
    catalog_durability: CatalogDurability,
    corrupt_catalog: Option<String>,
    last_saved_stamp: Option<SaveStamp>,
    dirty_since: Option<f64>,
    new_workspace_name: String,
    show_new_workspace: bool,
    show_remote_projects: bool,
    remote_projects: Vec<ProjectSummaryV1>,
    delete_workspace: Option<String>,
    key_dialog: KeyBackupDialog,
    transfer_dialog: WorkspaceTransferDialog,
    workspace_files: crate::workspace_file::WorkspaceFiles,
    show_recovery: bool,
    commit_msg: String,
    toasts: Vec<Toast>,
    log: Vec<String>,
    last_selection: BTreeSet<NodeId>,
    selection_history: SelectionHistory,
    show_chain: bool,
    quiet_flow: bool,
    now: f64,
}

fn install_text_fonts(context: &egui::Context) {
    const KOREAN_FALLBACK: &str = "Nanum Gothic";
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        KOREAN_FALLBACK.into(),
        std::sync::Arc::new(egui::FontData::from_static(
            crate::text_outline::OUTLINE_FONT,
        )),
    );
    for fallback_order in fonts.families.values_mut() {
        fallback_order.push(KOREAN_FALLBACK.into());
    }
    context.set_fonts(fonts);
}

impl MantisApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> MantisApp {
        install_text_fonts(&cc.egui_ctx);
        let get = |key: &str| cc.storage.and_then(|storage| storage.get_string(key));
        let name = get(K_NAME)
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "anon".to_string());
        let identity = get(K_SECRET)
            .and_then(|secret| Identity::from_secret_hex(&name, &secret).ok())
            .unwrap_or_else(|| Identity::generate(&name));
        let url = get(K_URL).unwrap_or_else(|| DEFAULT_SERVER_URL.to_string());
        let background_check = get(K_AUTO).as_deref() == Some("1");
        Self::with_identity(identity, url, background_check)
    }

    fn with_identity(identity: Identity, url: String, background_check: bool) -> MantisApp {
        let doc = Document::new_scoped(identity)
            .expect("secure randomness is required to create a scoped workspace");
        let public = doc.identity.public_hex();
        let id = format!("local-{}", &public[..12]);
        let web_remote = cfg!(target_arch = "wasm32");
        let remote = web_remote.then(|| RemoteAnchorV1 {
            base_url: url.clone(),
            project_id: DEFAULT_PROJECT_ID.into(),
            connection_confirmed: true,
            chain_format_version: 0,
            chain_id: None,
            genesis_hash: String::new(),
            last_synced_len: 0,
            last_synced_head: String::new(),
            access: AccessState::Unknown,
        });
        let snapshot = WorkspaceSnapshotV1 {
            format_version: WORKSPACE_FORMAT_VERSION,
            id: id.clone(),
            name: "Untitled".into(),
            updated_ms: now_ms(),
            chain: doc.chain.clone(),
            pending: Vec::new(),
            recovery_ops: Vec::new(),
            remote,
            view: ViewMetadataV1 {
                viewed_block: None,
                show_chain: false,
                show_nodes: false,
                show_design: true,
                selected_nodes: Vec::new(),
                camera: CameraMetadataV1::default(),
                construction_planes: Default::default(),
                named_construction_planes: Default::default(),
                current_layer: None,
                ortho: false,
                drawing_settings: Default::default(),
                surface_display: Default::default(),
                viewport_maximized: false,
                object_visibility: Default::default(),
                named_views: Default::default(),
                named_selections: Default::default(),
            },
        };
        let catalog = WorkspaceCatalogV1 {
            format_version: CATALOG_FORMAT_VERSION,
            active_id: id,
            settings: DeviceSettingsV1 {
                author_name: doc.identity.name.clone(),
                secret_hex: doc.identity.secret_hex(),
                default_server_url: url.clone(),
                background_check,
                key_backup_confirmed: false,
            },
            workspaces: vec![snapshot],
        };
        let mut sync = SyncClient::new(url);
        sync.auto_pull = background_check;
        MantisApp {
            doc,
            #[cfg(target_arch = "wasm32")]
            checked_canvas: None,
            editor: NodeEditor::new(),
            commands: CommandPalette::default(),
            design_panel: DesignPanel::default(),
            compact_pane: CompactPane::default(),
            show_model: true,
            #[cfg(not(target_arch = "wasm32"))]
            cad_io: crate::cad_io::CadIo::default(),
            show_inspector: true,
            show_nodes: false,
            facade: None,
            #[cfg(not(target_arch = "wasm32"))]
            delivery: Default::default(),
            export_obj_open: false,
            #[cfg(not(target_arch = "wasm32"))]
            export_obj_path: default_mesh_export_path("mantis-model.obj"),
            export_obj_status: String::new(),
            export_stl_open: false,
            export_stl_encoding: StlEncoding::default(),
            #[cfg(not(target_arch = "wasm32"))]
            export_stl_path: default_mesh_export_path("mantis-model.stl"),
            export_stl_status: String::new(),
            viewport: ViewportPanel::new(),
            sync,
            remote_attached: web_remote,
            remote_connection_confirmed: true,
            remote_ahead: false,
            adopting_remote: false,
            push_progress: None,
            workspace_name: "Untitled".into(),
            catalog,
            persistence: Persistence::new(),
            storage_ready: false,
            storage_disabled: false,
            catalog_durability: CatalogDurability::default(),
            corrupt_catalog: None,
            last_saved_stamp: None,
            dirty_since: None,
            new_workspace_name: "Untitled".into(),
            show_new_workspace: false,
            show_remote_projects: false,
            remote_projects: Vec::new(),
            delete_workspace: None,
            key_dialog: KeyBackupDialog::default(),
            transfer_dialog: WorkspaceTransferDialog::default(),
            workspace_files: crate::workspace_file::WorkspaceFiles::default(),
            show_recovery: false,
            commit_msg: String::new(),
            toasts: Vec::new(),
            log: Vec::new(),
            last_selection: BTreeSet::new(),
            selection_history: SelectionHistory::default(),
            show_chain: false,
            quiet_flow: false,
            now: 0.0,
        }
    }

    // ------------------------------------------------------------------
    // durable catalog
    // ------------------------------------------------------------------

    fn process_persistence(&mut self) {
        for event in self.persistence.drain() {
            match event {
                PersistEvent::Loaded(Ok(Some(json))) => {
                    let loaded = serde_json::from_str::<WorkspaceCatalogV1>(&json)
                        .map_err(|e| format!("saved workspace catalog is invalid JSON: {e}"))
                        .and_then(|catalog| {
                            catalog.validate()?;
                            Ok(catalog)
                        })
                        .and_then(|catalog| self.install_catalog(catalog));
                    match loaded {
                        Ok(()) => {
                            self.storage_ready = true;
                            self.catalog_durability.restored_catalog();
                            self.last_saved_stamp = Some(self.save_stamp());
                            self.log_line("restored workspace catalog");
                        }
                        Err(error) => {
                            self.storage_ready = true;
                            self.catalog_durability.require_durable_save();
                            self.corrupt_catalog = Some(json);
                            self.toast(format!("saved workspaces were not opened: {error}"), true);
                        }
                    }
                }
                PersistEvent::Loaded(Ok(None)) => {
                    self.storage_ready = true;
                    self.catalog_durability.require_durable_save();
                    self.persist_now();
                    self.log_line("migrated legacy settings into workspace storage");
                }
                PersistEvent::Loaded(Err(error)) => {
                    self.storage_ready = true;
                    self.storage_disabled = true;
                    self.catalog_durability.require_durable_save();
                    self.toast(error, true);
                }
                PersistEvent::Saved { generation } => {
                    self.catalog_durability.saved(generation);
                }
                PersistEvent::SaveFailed { generation, error } => {
                    let latest = self.catalog_durability.is_latest(generation);
                    self.catalog_durability.failed(generation);
                    if latest {
                        self.storage_disabled = true;
                    }
                    self.toast(error, true);
                }
            }
        }
    }

    fn install_catalog(&mut self, catalog: WorkspaceCatalogV1) -> Result<(), String> {
        let identity =
            Identity::from_secret_hex(&catalog.settings.author_name, &catalog.settings.secret_hex)
                .map_err(|e| format!("saved identity is invalid: {e}"))?;
        let snapshot = catalog
            .active()
            .cloned()
            .ok_or_else(|| "active workspace is missing".to_string())?;
        snapshot.validate_envelope()?;
        let doc = Document::restore(
            identity,
            snapshot.chain.clone(),
            snapshot.pending.clone(),
            snapshot.recovery_ops.clone(),
            snapshot.view.viewed_block,
        )?;
        let remote = snapshot.remote.clone();
        let mut sync = SyncClient::new(
            remote
                .as_ref()
                .map(|anchor| anchor.base_url.clone())
                .unwrap_or_else(|| catalog.settings.default_server_url.clone()),
        );
        if let Some(anchor) = &remote {
            sync.project_id = anchor.project_id.clone();
            sync.last_info = remote_info_from_anchor(anchor);
        }
        sync.auto_pull = catalog.settings.background_check;
        self.doc = doc;
        self.workspace_name = snapshot.name;
        self.show_chain = snapshot.view.show_chain;
        self.show_nodes = snapshot.view.show_nodes;
        self.show_inspector = snapshot.view.show_design;
        self.close_drafts();
        self.editor.selection = snapshot.view.selected_nodes.into_iter().collect();
        restore_camera(&mut self.viewport, &snapshot.view.camera);
        self.viewport.construction_planes = snapshot.view.construction_planes;
        self.viewport.named_construction_planes = snapshot.view.named_construction_planes;
        self.viewport.current_layer = snapshot.view.current_layer;
        self.viewport.ortho = snapshot.view.ortho;
        self.viewport.drawing_settings = snapshot.view.drawing_settings;
        self.viewport.surface_display = snapshot.view.surface_display;
        self.viewport.maximized = snapshot.view.viewport_maximized;
        self.viewport.object_visibility = snapshot.view.object_visibility;
        self.viewport.named_views = snapshot.view.named_views;
        self.viewport.named_selections = snapshot.view.named_selections;
        self.viewport.clear_edge_overlay();
        self.last_selection.clear();
        self.selection_history = SelectionHistory::default();
        self.sync = sync;
        self.sync.public_key = self.doc.identity.public_hex();
        self.sync.local_chain_format = self.doc.chain.format_version().unwrap_or(1);
        self.remote_attached = remote.is_some();
        self.remote_connection_confirmed = remote
            .as_ref()
            .is_none_or(|anchor| anchor.connection_confirmed);
        self.remote_ahead = false;
        self.adopting_remote = false;
        self.push_progress = None;
        self.catalog = catalog;
        Ok(())
    }

    fn snapshot(&self, update_timestamp: bool) -> WorkspaceSnapshotV1 {
        let previous = self.catalog.active();
        let base_url = self.sync.url.trim().trim_end_matches('/').to_string();
        let previous_remote = previous
            .and_then(|workspace| workspace.remote.as_ref())
            .filter(|remote| {
                remote.base_url.trim().trim_end_matches('/') == base_url
                    && remote.project_id == self.sync.project_id
            });
        let info = self.sync.last_info.as_ref();
        let synced_info = info.filter(|value| self.remote_is_local_prefix(value));
        let remote = self.remote_attached.then(|| RemoteAnchorV1 {
            base_url,
            project_id: self.sync.project_id.clone(),
            connection_confirmed: self.remote_connection_confirmed,
            chain_format_version: info
                .map(|value| value.chain_format_version)
                .or_else(|| previous_remote.map(|value| value.chain_format_version))
                .unwrap_or_else(|| self.doc.chain.format_version().unwrap_or(1)),
            chain_id: info
                .and_then(|value| value.chain_id.clone())
                .or_else(|| previous_remote.and_then(|value| value.chain_id.clone()))
                .or_else(|| self.doc.chain.chain_id().ok().flatten().map(str::to_owned)),
            genesis_hash: info
                .map(|value| value.genesis_hash.clone())
                .or_else(|| previous_remote.map(|value| value.genesis_hash.clone()))
                .unwrap_or_else(|| self.doc.chain.blocks[0].hash.clone()),
            last_synced_len: synced_info
                .map(|value| value.len)
                .or_else(|| previous_remote.map(|value| value.last_synced_len))
                .unwrap_or(0),
            last_synced_head: synced_info
                .map(|value| value.head.clone())
                .or_else(|| previous_remote.map(|value| value.last_synced_head.clone()))
                .unwrap_or_default(),
            access: info
                .map(|value| value.access)
                .or_else(|| previous_remote.map(|value| value.access))
                .unwrap_or_default(),
        });
        WorkspaceSnapshotV1 {
            format_version: WORKSPACE_FORMAT_VERSION,
            id: self.catalog.active_id.clone(),
            name: nonempty_name(&self.workspace_name),
            updated_ms: if update_timestamp {
                now_ms()
            } else {
                previous.map(|value| value.updated_ms).unwrap_or(0)
            },
            chain: self.doc.chain.clone(),
            pending: self.doc.pending.clone(),
            recovery_ops: self.doc.recovery_ops.clone(),
            remote,
            view: ViewMetadataV1 {
                viewed_block: self.doc.view_index(),
                show_chain: self.show_chain,
                show_nodes: self.show_nodes,
                show_design: self.show_inspector,
                selected_nodes: self.editor.selection.iter().copied().collect(),
                camera: self.viewport.camera.into(),
                construction_planes: self.viewport.construction_planes.clone(),
                named_construction_planes: self.viewport.named_construction_planes.clone(),
                current_layer: self.viewport.current_layer,
                ortho: self.viewport.ortho,
                drawing_settings: self.viewport.drawing_settings,
                surface_display: self.viewport.surface_display,
                viewport_maximized: self.viewport.maximized,
                object_visibility: self.viewport.object_visibility.clone(),
                named_views: self.viewport.named_views.clone(),
                named_selections: self.viewport.named_selections.clone(),
            },
        }
    }

    fn refresh_catalog(&mut self, update_timestamp: bool) {
        self.catalog.settings.author_name = self.doc.identity.name.clone();
        self.catalog.settings.secret_hex = self.doc.identity.secret_hex();
        self.catalog.settings.default_server_url = self.sync.url.clone();
        self.catalog.settings.background_check = self.sync.auto_pull;
        let snapshot = self.snapshot(update_timestamp);
        self.catalog.replace(snapshot);
    }

    fn catalog_json(&mut self, update_timestamp: bool) -> Result<String, String> {
        self.refresh_catalog(update_timestamp);
        serde_json::to_string_pretty(&self.catalog)
            .map_err(|e| format!("cannot serialize workspaces: {e}"))
    }

    fn save_stamp(&self) -> SaveStamp {
        SaveStamp {
            active_id: self.catalog.active_id.clone(),
            workspaces: self
                .catalog
                .workspaces
                .iter()
                .map(|w| (w.id.clone(), w.updated_ms))
                .collect(),
            name: self.workspace_name.clone(),
            author: self.doc.identity.name.clone(),
            public_key: self.doc.identity.public_hex(),
            key_backup_confirmed: self.catalog.settings.key_backup_confirmed,
            revision: self.doc.persistence_revision(),
            head: self.doc.chain.head().hash.clone(),
            pending: self.doc.pending.len(),
            recovery: self.doc.recovery_ops.len(),
            url: self.sync.url.clone(),
            project: self.sync.project_id.clone(),
            background_check: self.sync.auto_pull,
            remote_attached: self.remote_attached,
            remote_confirmed: self.remote_connection_confirmed,
            remote_info: self.sync.last_info.clone(),
            view: ViewMetadataV1 {
                viewed_block: self.doc.view_index(),
                show_chain: self.show_chain,
                show_nodes: self.show_nodes,
                show_design: self.show_inspector,
                selected_nodes: self.editor.selection.iter().copied().collect(),
                camera: self.viewport.camera.into(),
                construction_planes: self.viewport.construction_planes.clone(),
                named_construction_planes: self.viewport.named_construction_planes.clone(),
                current_layer: self.viewport.current_layer,
                ortho: self.viewport.ortho,
                drawing_settings: self.viewport.drawing_settings,
                surface_display: self.viewport.surface_display,
                viewport_maximized: self.viewport.maximized,
                object_visibility: self.viewport.object_visibility.clone(),
                named_views: self.viewport.named_views.clone(),
                named_selections: self.viewport.named_selections.clone(),
            },
        }
    }

    fn persist_now(&mut self) {
        if !self.storage_ready || self.storage_disabled || self.corrupt_catalog.is_some() {
            // Workspace transitions still need a current in-memory snapshot
            // when durable storage is unavailable.
            self.refresh_catalog(true);
            return;
        }
        match self.catalog_json(true) {
            Ok(json) => {
                self.last_saved_stamp = Some(self.save_stamp());
                self.dirty_since = None;
                let ticket = self.persistence.save(json);
                self.catalog_durability.requested(ticket);
            }
            Err(error) => self.toast(error, true),
        }
    }

    fn autosave(&mut self, ctx: &egui::Context) {
        if !self.storage_ready || self.storage_disabled || self.corrupt_catalog.is_some() {
            return;
        }
        let stamp = self.save_stamp();
        if self.last_saved_stamp.as_ref() == Some(&stamp) {
            self.dirty_since = None;
            return;
        }
        if self.dirty_since.is_none() {
            self.dirty_since = Some(self.now);
        }
        if self
            .dirty_since
            .is_some_and(|since| self.now - since >= AUTOSAVE_DEBOUNCE)
        {
            self.persist_now();
        } else if self.dirty_since.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    fn persist_framework_state(&mut self) {
        // The framework also calls save periodically and during shutdown.
        // Reuse the ticket for an identical snapshot already submitted by autosave.
        if self.last_saved_stamp.as_ref() != Some(&self.save_stamp()) {
            self.persist_now();
        }
    }

    fn switch_workspace(&mut self, id: &str) -> Result<(), String> {
        if id == self.catalog.active_id {
            return Ok(());
        }
        self.doc.end_gesture();
        self.persist_now();
        let snapshot = self
            .catalog
            .workspaces
            .iter()
            .find(|workspace| workspace.id == id)
            .cloned()
            .ok_or_else(|| format!("workspace `{id}` no longer exists"))?;
        let identity =
            Identity::from_secret_hex(&self.doc.identity.name, &self.doc.identity.secret_hex())
                .map_err(|e| format!("cannot restore signing identity: {e}"))?;
        let doc = Document::restore(
            identity,
            snapshot.chain.clone(),
            snapshot.pending.clone(),
            snapshot.recovery_ops.clone(),
            snapshot.view.viewed_block,
        )?;
        self.catalog.active_id = id.to_string();
        self.compact_pane = CompactPane::View;
        self.design_panel = DesignPanel::default();
        self.editor = NodeEditor::new();
        self.doc = doc;
        self.workspace_name = snapshot.name;
        self.show_chain = snapshot.view.show_chain;
        self.show_nodes = snapshot.view.show_nodes;
        self.show_inspector = snapshot.view.show_design;
        self.close_drafts();
        self.editor.selection = snapshot.view.selected_nodes.into_iter().collect();
        restore_camera(&mut self.viewport, &snapshot.view.camera);
        self.viewport.construction_planes = snapshot.view.construction_planes;
        self.viewport.named_construction_planes = snapshot.view.named_construction_planes;
        self.viewport.current_layer = snapshot.view.current_layer;
        self.viewport.ortho = snapshot.view.ortho;
        self.viewport.drawing_settings = snapshot.view.drawing_settings;
        self.viewport.surface_display = snapshot.view.surface_display;
        self.viewport.maximized = snapshot.view.viewport_maximized;
        self.viewport.object_visibility = snapshot.view.object_visibility;
        self.viewport.named_views = snapshot.view.named_views;
        self.viewport.named_selections = snapshot.view.named_selections;
        self.viewport.clear_edge_overlay();
        self.last_selection.clear();
        self.selection_history = SelectionHistory::default();
        if let Some(remote) = snapshot.remote {
            self.remote_attached = true;
            self.remote_connection_confirmed = remote.connection_confirmed;
            self.sync = SyncClient::new(remote.base_url.clone());
            self.sync.project_id = remote.project_id.clone();
            self.sync.last_info = remote_info_from_anchor(&remote);
        } else {
            self.remote_attached = false;
            self.remote_connection_confirmed = true;
            self.sync = SyncClient::new(self.catalog.settings.default_server_url.clone());
        }
        self.sync.auto_pull = self.catalog.settings.background_check;
        self.sync.public_key = self.doc.identity.public_hex();
        self.sync.local_chain_format = self.doc.chain.format_version().unwrap_or(1);
        self.remote_ahead = false;
        self.adopting_remote = false;
        self.push_progress = None;
        self.persist_now();
        Ok(())
    }

    fn create_workspace(&mut self, name: &str) -> Result<(), String> {
        self.doc.end_gesture();
        self.persist_now();
        let id = next_workspace_id(&self.catalog);
        let identity =
            Identity::from_secret_hex(&self.doc.identity.name, &self.doc.identity.secret_hex())
                .map_err(|e| format!("cannot restore signing identity: {e}"))?;
        let doc = Document::new_scoped(identity)?;
        let snapshot = WorkspaceSnapshotV1 {
            format_version: WORKSPACE_FORMAT_VERSION,
            id: id.clone(),
            name: nonempty_name(name),
            updated_ms: now_ms(),
            chain: doc.chain.clone(),
            pending: Vec::new(),
            recovery_ops: Vec::new(),
            remote: None,
            view: ViewMetadataV1 {
                show_design: true,
                ..Default::default()
            },
        };
        self.catalog.active_id = id;
        self.catalog.workspaces.push(snapshot);
        self.doc = doc;
        self.workspace_name = nonempty_name(name);
        self.editor.selection.clear();
        self.last_selection.clear();
        self.selection_history = SelectionHistory::default();
        self.viewport.camera = Default::default();
        self.viewport.construction_planes.clear();
        self.viewport.clear_construction_plane_history();
        self.viewport.named_construction_planes = Default::default();
        self.viewport.current_layer = None;
        self.viewport.ortho = false;
        self.viewport.drawing_settings = Default::default();
        self.viewport.surface_display = Default::default();
        self.viewport.maximized = false;
        self.viewport.object_visibility = Default::default();
        self.viewport.named_views = Default::default();
        self.viewport.named_selections = Default::default();
        self.viewport.clear_edge_overlay();
        self.viewport.cancel_drawing();
        self.show_chain = false;
        self.show_inspector = true;
        self.show_nodes = false;
        self.close_drafts();
        self.remote_attached = false;
        self.remote_connection_confirmed = true;
        let mut sync = SyncClient::new(self.catalog.settings.default_server_url.clone());
        sync.auto_pull = self.catalog.settings.background_check;
        sync.public_key = self.doc.identity.public_hex();
        sync.local_chain_format = self.doc.chain.format_version().unwrap_or(1);
        self.sync = sync;
        self.remote_ahead = false;
        self.adopting_remote = false;
        self.push_progress = None;
        self.persist_now();
        Ok(())
    }

    fn close_drafts(&mut self) {
        self.facade = None;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.delivery = Default::default();
        }
    }

    fn duplicate_workspace(&mut self) -> Result<(), String> {
        self.doc.end_gesture();
        self.persist_now();
        let mut copy = self.snapshot(true);
        copy.id = next_workspace_id(&self.catalog);
        copy.name = format!("{} copy", nonempty_name(&self.workspace_name));
        self.catalog.active_id = copy.id.clone();
        self.catalog.workspaces.push(copy.clone());
        self.workspace_name = copy.name;
        self.close_drafts();
        self.persist_now();
        Ok(())
    }

    fn delete_workspace_now(&mut self, id: &str) -> Result<(), String> {
        if self.catalog.workspaces.len() <= 1 {
            return Err("the last workspace cannot be deleted".into());
        }
        let was_active = self.catalog.active_id == id;
        self.persist_now();
        if was_active {
            let next = self
                .catalog
                .workspaces
                .iter()
                .find(|workspace| workspace.id != id)
                .map(|workspace| workspace.id.clone())
                .ok_or_else(|| "the last workspace cannot be deleted".to_string())?;
            self.switch_workspace(&next)?;
        }
        self.catalog
            .workspaces
            .retain(|workspace| workspace.id != id);
        self.persist_now();
        Ok(())
    }

    // ------------------------------------------------------------------
    // toasts / log
    // ------------------------------------------------------------------

    fn toast(&mut self, text: impl Into<String>, error: bool) {
        let text = text.into();
        self.log_line(&text);
        self.toasts.push(Toast {
            text,
            error,
            expires: self.now + TOAST_SECS,
        });
    }

    fn log_line(&mut self, text: &str) {
        self.log.push(text.to_string());
        if self.log.len() > 120 {
            self.log.remove(0);
        }
    }

    fn show_toasts(&mut self, ctx: &egui::Context) {
        self.toasts.retain(|toast| toast.expires > self.now);
        if self.toasts.is_empty() {
            return;
        }
        let bottom = if compact_layout(ctx.screen_rect().size()) {
            60.0
        } else {
            12.0
        };
        egui::Area::new(egui::Id::new("mantis_toasts"))
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-12.0, -bottom))
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                ui.set_max_width((ctx.screen_rect().width() - 24.0).clamp(80.0, 480.0));
                for toast in &self.toasts {
                    let (background, foreground) = if toast.error {
                        (
                            egui::Color32::from_rgb(0x48, 0x22, 0x22),
                            egui::Color32::from_rgb(0xff, 0xb4, 0xa8),
                        )
                    } else {
                        (
                            egui::Color32::from_rgb(0x20, 0x36, 0x28),
                            egui::Color32::from_rgb(0xa8, 0xe8, 0xb4),
                        )
                    };
                    egui::Frame::popup(ui.style())
                        .fill(background)
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new(&toast.text).color(foreground));
                        });
                }
            });
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }

    // ------------------------------------------------------------------
    // sync flows
    // ------------------------------------------------------------------

    fn process_sync(&mut self, ctx: &egui::Context) {
        for event in self.sync.drain() {
            let flow = self.sync.flow;
            match (flow, event) {
                (
                    flow,
                    SyncEvent::PreflightOk {
                        api_version,
                        app_version,
                        git_sha,
                    },
                ) if flow != Flow::Idle => {
                    self.sync.server_api_version = api_version;
                    self.sync.server_app_version = app_version;
                    self.sync.server_git_sha = git_sha;
                    self.sync.continue_after_preflight(ctx);
                }
                (Flow::Projects, SyncEvent::Projects(projects)) => {
                    self.sync.flow = Flow::Idle;
                    self.remote_projects = projects;
                    self.show_remote_projects = true;
                }
                (Flow::Check, SyncEvent::Info(info)) => {
                    if let Err(error) = self.handle_check_info(info) {
                        if self.quiet_flow {
                            self.log_line(&format!("remote check rejected: {error}"));
                        } else {
                            self.toast(error, true);
                        }
                    }
                    self.sync.flow = Flow::Idle;
                }
                (Flow::Pull, SyncEvent::Info(info)) => self.handle_pull_info(info, ctx),
                (
                    Flow::Pull,
                    SyncEvent::Blocks {
                        from,
                        blocks,
                        next_from,
                        state,
                    },
                ) => self.handle_pull_blocks(from, blocks, next_from, state, ctx, false),
                (Flow::Push { .. }, SyncEvent::Info(info)) => self.handle_push_info(info, ctx),
                (
                    Flow::Push { .. },
                    SyncEvent::Blocks {
                        from,
                        blocks,
                        next_from,
                        state,
                    },
                ) => self.handle_pull_blocks(from, blocks, next_from, state, ctx, true),
                (
                    Flow::Push { .. },
                    SyncEvent::PushOk {
                        len,
                        head,
                        appended,
                    },
                ) => self.handle_push_ok(len, head, appended, ctx),
                (Flow::Push { .. }, SyncEvent::PushConflict { code, msg }) => {
                    self.sync.flow = Flow::Idle;
                    self.push_progress = None;
                    self.remote_ahead = true;
                    self.toast(
                        format!("push conflict [{code}]: {msg}; Pull and review before retrying"),
                        true,
                    );
                }
                (
                    active_flow,
                    SyncEvent::Failed {
                        context,
                        status,
                        code,
                        msg,
                    },
                ) => {
                    self.sync.flow = Flow::Idle;
                    if matches!(active_flow, Flow::Push { .. }) {
                        self.push_progress = None;
                    }
                    let status = status
                        .map(|value| format!(" HTTP {value}"))
                        .unwrap_or_default();
                    let line = format!("sync {context} failed{status} [{code}]: {msg}");
                    if self.quiet_flow {
                        self.log_line(&line);
                    } else {
                        self.toast(line, true);
                    }
                }
                (Flow::Idle, _) => {}
                (Flow::Projects | Flow::Check | Flow::Pull | Flow::Push { .. }, _) => {}
            }
        }
        if self.sync.flow == Flow::Idle && self.quiet_flow {
            self.quiet_flow = false;
        }
    }

    fn handle_check_info(&mut self, info: RemoteInfo) -> Result<(), String> {
        self.check_remote_identity(&info)?;
        match compare_heads(&self.doc.chain.blocks, info.len, &info.head) {
            HeadRelation::Same | HeadRelation::LocalAhead => self.remote_ahead = false,
            HeadRelation::RemoteAhead => self.remote_ahead = true,
            HeadRelation::Diverged | HeadRelation::InvalidRemote => {
                self.log_line("remote check detected divergent or invalid history");
                self.remote_ahead = true;
            }
        }
        self.sync.last_info = Some(info);
        Ok(())
    }

    fn remote_is_local_prefix(&self, info: &RemoteInfo) -> bool {
        matches!(
            compare_heads(&self.doc.chain.blocks, info.len, &info.head),
            HeadRelation::Same | HeadRelation::LocalAhead
        )
    }

    fn check_remote_identity(&self, info: &RemoteInfo) -> Result<(), String> {
        Self::validate_remote_identity(
            &self.doc.chain,
            self.doc.is_pristine(),
            &self.sync.project_id,
            info,
        )
    }

    fn validate_remote_identity(
        local_chain: &mantis_chain::Chain,
        local_is_pristine: bool,
        requested_project: &str,
        info: &RemoteInfo,
    ) -> Result<(), String> {
        if !info.project_id.is_empty() && info.project_id != requested_project {
            return Err(format!(
                "remote returned project `{}` while `{}` was requested",
                info.project_id, requested_project
            ));
        }
        let local_genesis = &local_chain.blocks[0].hash;
        if !info.genesis_hash.is_empty()
            && info.genesis_hash != *local_genesis
            && !local_is_pristine
        {
            return Err(
                "remote genesis differs from this workspace; open it in a new workspace".into(),
            );
        }
        if info.genesis_hash == *local_genesis {
            let local_format = local_chain
                .format_version()
                .map_err(|error| format!("local chain format is invalid: {error}"))?;
            if info.chain_format_version != local_format {
                return Err(format!(
                    "chain format mismatch: local v{local_format}, remote v{}",
                    info.chain_format_version
                ));
            }
            let local_chain_id = local_chain
                .chain_id()
                .map_err(|error| format!("local chain id is invalid: {error}"))?;
            if info.chain_id.as_deref() != local_chain_id {
                return Err("remote chain id differs from this workspace".into());
            }
        }
        Ok(())
    }

    fn handle_pull_info(&mut self, info: RemoteInfo, ctx: &egui::Context) {
        if let Err(error) = self.check_remote_identity(&info) {
            self.sync.flow = Flow::Idle;
            self.toast(error, true);
            return;
        }
        let ours = self.doc.chain.len();
        let local_head = self.doc.chain.head().hash.clone();
        let needs_adoption = !info.genesis_hash.is_empty()
            && info.genesis_hash != self.doc.chain.blocks[0].hash
            && self.doc.is_pristine();
        self.sync.last_info = Some(info.clone());
        if needs_adoption {
            self.adopting_remote = true;
            self.sync.fetch_blocks(0, ctx);
        } else if info.len > ours {
            self.sync.fetch_blocks(ours, ctx);
        } else if info.len == ours && info.head != local_head {
            self.sync.flow = Flow::Idle;
            self.remote_ahead = true;
            self.toast(
                "divergent history: local and remote have equal length but different heads",
                true,
            );
        } else if info.len < ours && !self.remote_is_local_prefix(&info) {
            self.sync.flow = Flow::Idle;
            self.remote_ahead = true;
            self.toast(
                "divergent history: remote head is not a prefix of local history",
                true,
            );
        } else {
            self.sync.flow = Flow::Idle;
            self.remote_ahead = false;
            if info.len < ours {
                self.toast(
                    "local commits are ahead; Push explicitly to publish them",
                    false,
                );
            } else {
                self.toast("chain up to date", false);
            }
        }
    }

    fn handle_push_info(&mut self, info: RemoteInfo, ctx: &egui::Context) {
        self.push_progress = None;
        if let Err(error) = self.check_remote_identity(&info) {
            self.sync.flow = Flow::Idle;
            self.toast(error, true);
            return;
        }
        if matches!(info.access, AccessState::ReadOnly) {
            self.sync.flow = Flow::Idle;
            self.toast("this signing key has read-only access", true);
            return;
        }
        let ours = self.doc.chain.len();
        if info.len > ours {
            self.sync.last_info = Some(info);
            self.sync.flow = Flow::Idle;
            self.remote_ahead = true;
            self.toast("remote is ahead; Pull and review before Push", true);
            return;
        }
        if info.len == 0 || info.len > self.doc.chain.blocks.len() {
            self.sync.flow = Flow::Idle;
            self.toast("remote returned an invalid chain length", true);
            return;
        }
        let expected = &self.doc.chain.blocks[info.len - 1].hash;
        if *expected != info.head {
            self.sync.flow = Flow::Idle;
            self.remote_ahead = true;
            self.toast(
                "divergent history: remote head is not a prefix of local history",
                true,
            );
            return;
        }
        let len = info.len;
        let head = info.head.clone();
        self.sync.last_info = Some(info);
        if len == ours {
            self.sync.flow = Flow::Idle;
            self.toast("nothing to push (Commit first)", false);
            return;
        }
        match PushProgress::new(&self.doc.chain.blocks, len, &head) {
            Ok(progress) => {
                self.push_progress = Some(progress);
                if let Err(error) = self.post_next_push_chunk(ctx) {
                    self.sync.flow = Flow::Idle;
                    self.push_progress = None;
                    self.toast(format!("push cannot start: {error}"), true);
                }
            }
            Err(error) => {
                self.sync.flow = Flow::Idle;
                self.toast(format!("push cannot start: {error}"), true);
            }
        }
    }

    fn handle_push_ok(&mut self, len: usize, head: String, appended: usize, ctx: &egui::Context) {
        let completed = match self.push_progress.as_mut() {
            Some(progress) => progress.acknowledge(&self.doc.chain.blocks, len, &head, appended),
            None => Err("received a push response without active progress".into()),
        };
        let completed = match completed {
            Ok(completed) => completed,
            Err(error) => {
                self.sync.flow = Flow::Idle;
                self.push_progress = None;
                self.remote_ahead = true;
                self.toast(
                    format!("invalid push response: {error}; Check or Pull before retrying"),
                    true,
                );
                return;
            }
        };
        if let Some(info) = &mut self.sync.last_info {
            info.len = len;
            info.head = head;
        }
        if completed {
            let total = self
                .push_progress
                .as_ref()
                .map(PushProgress::total_appended)
                .unwrap_or(0);
            self.sync.flow = Flow::Idle;
            self.push_progress = None;
            self.remote_ahead = false;
            self.toast(
                format!("pushed {total} block(s) ✓ (remote at {len})"),
                false,
            );
        } else if let Err(error) = self.post_next_push_chunk(ctx) {
            self.sync.flow = Flow::Idle;
            self.push_progress = None;
            self.remote_ahead = true;
            self.toast(format!("push stopped: {error}"), true);
        }
    }

    fn handle_pull_blocks(
        &mut self,
        from: usize,
        mut blocks: Vec<mantis_chain::Block>,
        next_from: Option<usize>,
        page_state: PageState,
        ctx: &egui::Context,
        push_flow: bool,
    ) {
        let Some(target) = self.sync.last_info.clone() else {
            self.sync.flow = Flow::Idle;
            self.toast("received blocks without a frozen Pull target", true);
            return;
        };
        if page_state.genesis != target.genesis_hash
            || page_state.len < target.len
            || (page_state.len == target.len && page_state.head != target.head)
        {
            self.sync.flow = Flow::Idle;
            self.toast("remote changed incompatibly during paginated Pull", true);
            return;
        }
        let expected_from = if self.adopting_remote {
            0
        } else {
            self.doc.chain.len()
        };
        if from != expected_from {
            self.sync.flow = Flow::Idle;
            self.toast(
                format!("non-contiguous block page {from}; expected {expected_from}"),
                true,
            );
            return;
        }
        let remaining = target.len.saturating_sub(from);
        blocks.truncate(remaining);
        if blocks.is_empty() && from < target.len {
            self.sync.flow = Flow::Idle;
            self.toast(
                "remote returned an empty block page before the Pull target",
                true,
            );
            return;
        }
        let ok = if self.adopting_remote {
            self.adopting_remote = false;
            match self.doc.adopt_remote(blocks) {
                Ok(_) => true,
                Err(error) => {
                    self.toast(error, true);
                    false
                }
            }
        } else {
            self.merge_blocks(&blocks)
        };
        if !ok {
            self.sync.flow = Flow::Idle;
            return;
        }
        match next_page(self.doc.chain.len(), target.len, next_from) {
            Ok(Some(next)) => self.sync.fetch_blocks(next, ctx),
            Ok(None) => {
                if self.doc.chain.head().hash != target.head {
                    self.sync.flow = Flow::Idle;
                    self.remote_ahead = true;
                    self.toast("Pull target head did not match the replayed history", true);
                    return;
                }
                self.sync.flow = Flow::Idle;
                self.remote_ahead = false;
                self.toast(
                    format!("opened remote history ({} blocks)", target.len),
                    false,
                );
                if push_flow {
                    self.toast("remote changes pulled; review, then Push again", false);
                }
            }
            Err(error) => {
                self.sync.flow = Flow::Idle;
                self.remote_ahead = true;
                self.toast(format!("pagination failed: {error}"), true);
            }
        }
    }

    fn merge_blocks(&mut self, blocks: &[mantis_chain::Block]) -> bool {
        match self.doc.merge_remote(blocks) {
            Ok(report) => {
                if report.appended > 0 {
                    self.toast(format!("pulled {} block(s)", report.appended), false);
                }
                if report.dropped > 0 {
                    self.show_recovery = true;
                    self.toast(
                        format!(
                            "{} pending op(s) conflicted and were preserved in Recovery",
                            report.dropped
                        ),
                        true,
                    );
                }
                true
            }
            Err(error) => {
                self.toast(format!("merge failed: {error}"), true);
                false
            }
        }
    }

    fn post_next_push_chunk(&mut self, ctx: &egui::Context) -> Result<(), String> {
        let progress = self
            .push_progress
            .as_ref()
            .ok_or_else(|| "push progress is missing".to_string())?;
        let base_len = progress.acknowledged_len();
        let chunk = build_push_chunk(
            &self.doc.chain.blocks,
            base_len,
            progress.acknowledged_head(),
            progress.target_len(),
        )?;
        let end_len = chunk.end_len;
        let body_len = chunk.body.len();
        let block_count = chunk.block_count;
        let op_count = chunk.op_count;
        self.push_progress
            .as_mut()
            .expect("push progress checked above")
            .mark_inflight(end_len)?;
        self.log_line(&format!(
            "pushing blocks {base_len}..{end_len} ({block_count} blocks, {op_count} ops, {body_len} bytes)"
        ));
        self.sync.post_push_body(chunk.body, ctx);
        Ok(())
    }

    // ------------------------------------------------------------------
    // UI helpers
    // ------------------------------------------------------------------

    fn undo_pending(&mut self, errors: &mut Vec<String>) {
        match self.doc.undo_pending() {
            Ok(count) => self.toast(format!("undid {count} pending op(s)"), false),
            Err(error) => errors.push(error),
        }
    }

    fn redo_pending(&mut self, errors: &mut Vec<String>) {
        match self.doc.redo_pending() {
            Ok(count) => self.toast(format!("redid {count} pending op(s)"), false),
            Err(error) => errors.push(error),
        }
    }

    fn history_shortcuts(&mut self, ctx: &egui::Context, errors: &mut Vec<String>) {
        if ctx.wants_keyboard_input() || !self.doc.editable() {
            return;
        }
        let redo = ctx.input_mut(|input| {
            input.consume_shortcut(&egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                egui::Key::Z,
            )) || input.consume_shortcut(&egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND,
                egui::Key::Y,
            ))
        });
        if redo {
            if self.doc.can_redo() {
                self.redo_pending(errors);
            }
            return;
        }
        let undo = ctx.input_mut(|input| {
            input.consume_shortcut(&egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND,
                egui::Key::Z,
            ))
        });
        if undo && self.doc.can_undo() {
            self.undo_pending(errors);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn export_editable_ghx(&mut self, errors: &mut Vec<String>) {
        let xml = match crate::grasshopper::export_for_editing(self.doc.display_graph()) {
            Ok(xml) => xml,
            Err((node, message)) => {
                if let Some(id) = node {
                    self.editor.selection = [id].into();
                    self.show_nodes = true;
                    self.editor.focus_selection(&self.doc);
                }
                errors.push(message);
                return;
            }
        };
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Grasshopper definition", &["ghx"])
            .set_file_name("design.ghx")
            .save_file()
        {
            let path = crate::delivery_panel::with_ghx_extension(path);
            match crate::cad_io::write_new(&path, xml.as_bytes()) {
                Ok(()) => self.toast(format!("Exported {}", path.display()), false),
                Err(error) => errors.push(error),
            }
        }
    }

    fn workspace_controls(&mut self, ui: &mut egui::Ui, errors: &mut Vec<String>) {
        let compact = compact_layout(ui.ctx().screen_rect().size());
        if !compact {
            ui.label("workspace:");
            if self.storage_disabled {
                ui.colored_label(egui::Color32::LIGHT_RED, "storage unavailable");
            }
        }
        let active = self.catalog.active_id.clone();
        let mut selected = None;
        egui::ComboBox::from_id_salt("workspace_picker")
            .truncate()
            .selected_text(nonempty_name(&self.workspace_name))
            .show_ui(ui, |ui| {
                for workspace in &self.catalog.workspaces {
                    if ui
                        .selectable_label(workspace.id == active, &workspace.name)
                        .clicked()
                    {
                        selected = Some(workspace.id.clone());
                    }
                }
            });
        if let Some(id) = selected {
            if let Err(error) = self.switch_workspace(&id) {
                errors.push(error);
            }
        }
        ui.add(
            egui::TextEdit::singleline(&mut self.workspace_name)
                .desired_width(110.0)
                .hint_text("workspace name"),
        );
        ui.end_row();
        if ui
            .button(if compact { "New" } else { "＋" })
            .on_hover_text("new workspace")
            .clicked()
        {
            self.new_workspace_name = "Untitled".into();
            self.show_new_workspace = true;
        }
        if ui.button("duplicate").clicked() {
            if let Err(error) = self.duplicate_workspace() {
                errors.push(error);
            }
        }
    }

    fn file_menu(&mut self, ui: &mut egui::Ui, errors: &mut Vec<String>) {
        ui.menu_button("File", |ui| {
            if compact_layout(ui.ctx().screen_rect().size()) {
                ui.spacing_mut().interact_size.y =
                    ((ui.ctx().screen_rect().height() - 104.0) / 8.0).clamp(22.0, 40.0);
            }
            if ui.button("Open tower example").clicked() {
                if let Err(error) = self.open_tower_example() {
                    errors.push(error);
                }
                ui.close_menu();
            }
            if ui.button("Open workspace / chain…    Ctrl/Cmd+O").clicked() {
                if let Err(error) = self
                    .workspace_files
                    .open(ui.ctx(), LocalFileKind::Workspace)
                {
                    errors.push(error);
                }
                ui.close_menu();
            }
            for format in GeometryImportFormat::ALL {
                let button = egui::Button::new(format!("Import {}…", format.file_label()));
                if ui.add_enabled(self.doc.editable(), button).clicked() {
                    let kind = LocalFileKind::Geometry {
                        format,
                        workspace_id: self.catalog.active_id.clone(),
                    };
                    if let Err(error) = self.workspace_files.open(ui.ctx(), kind) {
                        errors.push(error);
                    }
                    ui.close_menu();
                }
            }
            if ui.button("Save .mantis as…    Ctrl/Cmd+S").clicked() {
                self.save_workspace_file(errors);
                ui.close_menu();
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                if ui.button("Export GHX…").clicked() {
                    self.export_editable_ghx(errors);
                    ui.close_menu();
                }
                if ui.button("Version proof…").clicked() {
                    self.delivery.show(&self.doc);
                    ui.close_menu();
                }
            }
            if ui.button("Export DXF drawing…").clicked() {
                if let Err(error) = self.export_dxf() {
                    errors.push(error);
                }
                ui.close_menu();
            }
            ui.separator();
            if ui.button("Copy / paste workspace JSON…").clicked() {
                self.transfer_dialog.open = true;
                self.transfer_dialog.error.clear();
                ui.close_menu();
            }
        });
    }

    fn delete_button(&mut self, ui: &mut egui::Ui) {
        if ui.button("delete").clicked() {
            self.delete_workspace = Some(self.catalog.active_id.clone());
        }
    }

    fn identity_controls(&mut self, ui: &mut egui::Ui) {
        ui.label("you:");
        ui.add(egui::TextEdit::singleline(&mut self.doc.identity.name).desired_width(80.0))
            .on_hover_text("author name recorded on commits");
        if ui.button("key…").clicked() {
            self.key_dialog.open = true;
            self.key_dialog.error.clear();
        }
        if !self.catalog.settings.key_backup_confirmed {
            ui.end_row();
            ui.colored_label(ui.visuals().warn_fg_color, "key backup not confirmed")
                .on_hover_text(concat!(
                    "Losing this device key loses signing access. ",
                    "Create an encrypted backup, copy or save it, then confirm it here."
                ));
        }
    }

    fn sync_controls(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let busy = self.sync.busy();
        let attach_label = if self.remote_attached {
            "detach"
        } else {
            "attach"
        };
        if ui
            .add_enabled(!busy, egui::Button::new(attach_label))
            .clicked()
        {
            self.remote_attached = !self.remote_attached;
            self.remote_connection_confirmed = true;
            self.sync.last_info = None;
            self.remote_ahead = false;
        }
        ui.label("server:");
        if ui
            .add_enabled(
                self.remote_attached && !self.sync.busy(),
                egui::TextEdit::singleline(&mut self.sync.url)
                    .desired_width(170.0)
                    .hint_text("same origin"),
            )
            .changed()
        {
            self.sync.last_info = None;
            self.remote_connection_confirmed = false;
            self.sync.server_api_version = 0;
            self.sync.server_app_version.clear();
            self.sync.server_git_sha.clear();
            self.remote_ahead = false;
        }
        ui.end_row();
        ui.label("project:");
        if ui
            .add_enabled(
                self.remote_attached && !self.sync.busy(),
                egui::TextEdit::singleline(&mut self.sync.project_id).desired_width(100.0),
            )
            .changed()
        {
            self.sync.last_info = None;
            self.remote_connection_confirmed = false;
            self.remote_ahead = false;
        }
        ui.end_row();
        if ui
            .add_enabled(self.remote_attached && !busy, egui::Button::new("Check"))
            .on_hover_text("read remote head without changing this workspace")
            .clicked()
        {
            self.quiet_flow = false;
            self.remote_connection_confirmed = true;
            self.sync.start_check(ctx);
        }
        if ui
            .add_enabled(!busy, egui::Button::new("Browse…"))
            .on_hover_text("list public projects on this server")
            .clicked()
        {
            self.quiet_flow = false;
            self.remote_connection_confirmed = true;
            self.sync.start_projects(ctx);
        }
        if ui
            .add_enabled(self.remote_attached && !busy, egui::Button::new("⬇ Pull"))
            .on_hover_text("explicitly fetch and replay remote blocks")
            .clicked()
        {
            self.quiet_flow = false;
            self.remote_connection_confirmed = true;
            self.sync.start_pull(ctx);
        }
        let writable = self
            .sync
            .last_info
            .as_ref()
            .map(|info| info.access != AccessState::ReadOnly)
            .unwrap_or(true);
        if ui
            .add_enabled(
                self.remote_attached && !busy && writable,
                egui::Button::new("⬆ Push"),
            )
            .on_hover_text("explicitly publish committed blocks")
            .clicked()
        {
            self.quiet_flow = false;
            self.push_progress = None;
            self.remote_connection_confirmed = true;
            self.sync.start_push(ctx);
        }
        ui.end_row();
        ui.checkbox(&mut self.sync.auto_pull, "background check")
            .on_hover_text("only checks whether remote is ahead; never Pulls automatically");
        if self.remote_attached && !self.remote_connection_confirmed {
            ui.colored_label(
                egui::Color32::from_rgb(0xe8, 0xc0, 0x6a),
                "unconfirmed remote",
            )
            .on_hover_text(concat!(
                "Imported server addresses never connect automatically. ",
                "Use Check, Pull, Push, or attach explicitly to confirm this origin."
            ));
        }
        if self.remote_ahead {
            ui.colored_label(
                egui::Color32::from_rgb(0xe8, 0xc0, 0x6a),
                "remote ahead/diverged",
            );
        } else if let Some(info) = &self.sync.last_info {
            ui.weak(info.access.label());
        }
        if !self.sync.server_app_version.is_empty() {
            let revision: String = self.sync.server_git_sha.chars().take(12).collect();
            ui.weak(format!("server {}", self.sync.server_app_version))
                .on_hover_text(format!(
                    "API v{}\nrevision {}",
                    self.sync.server_api_version,
                    if revision.is_empty() {
                        "unknown"
                    } else {
                        &revision
                    }
                ));
        }
        if busy {
            ui.spinner();
        }
    }

    fn commit_controls(&mut self, ui: &mut egui::Ui, errors: &mut Vec<String>) {
        let narrow = ui.available_width() < 380.0;
        if !narrow {
            ui.label("commit:");
        }
        let width = (ui.available_width() - 110.0).clamp(70.0, 220.0);
        ui.add(
            egui::TextEdit::singleline(&mut self.commit_msg)
                .hint_text("message…")
                .desired_width(width),
        );
        let can_commit = self.doc.editable() && !self.doc.pending.is_empty();
        if ui
            .add_enabled(
                can_commit,
                egui::Button::new(format!("Commit ({})", self.doc.pending.len())),
            )
            .clicked()
        {
            match self.doc.commit(&self.commit_msg, now_ms()) {
                Ok(count) => {
                    self.toast(format!("committed {count} op(s)"), false);
                    self.commit_msg.clear();
                }
                Err(error) => errors.push(error),
            }
        }
    }

    fn undo_controls(&mut self, ui: &mut egui::Ui, errors: &mut Vec<String>) {
        if ui
            .add_enabled(self.doc.can_undo(), egui::Button::new("Undo"))
            .on_hover_text(format!(
                "Undo one uncommitted edit (Ctrl/Cmd+Z)\n{} step(s) available",
                self.doc.undo_depth()
            ))
            .clicked()
        {
            self.undo_pending(errors);
        }
        if ui
            .add_enabled(self.doc.can_redo(), egui::Button::new("Redo"))
            .on_hover_text(format!(
                "Redo one uncommitted edit\n{} step(s) available",
                self.doc.redo_depth()
            ))
            .clicked()
        {
            self.redo_pending(errors);
        }
    }

    fn recovery_button(&mut self, ui: &mut egui::Ui) {
        if !self.doc.recovery_ops.is_empty()
            && ui
                .button(format!("Recovery ({})", self.doc.recovery_ops.len()))
                .clicked()
        {
            self.show_recovery = true;
        }
    }

    fn command_button(&mut self, ui: &mut egui::Ui) {
        if ui
            .button("Commands…")
            .on_hover_text("Rhino-style commands · Ctrl/Cmd+K")
            .clicked()
        {
            self.commands.show();
        }
    }

    fn mesh_controls(&mut self, ui: &mut egui::Ui) {
        #[cfg(not(target_arch = "wasm32"))]
        if ui
            .button("CAD…")
            .on_hover_text("Rhino / Grasshopper / STEP files and exact B-rep operations")
            .clicked()
        {
            self.cad_io.open = true;
        }
        if ui
            .button("OBJ…")
            .on_hover_text("Export visible meshes for other CAD and 3D apps")
            .clicked()
        {
            self.export_obj_open = true;
            self.export_obj_status.clear();
        }
        if ui
            .button("STL…")
            .on_hover_text("Export visible meshes for 3D printing and other CAD apps")
            .clicked()
        {
            self.export_stl_open = true;
            self.export_stl_status.clear();
        }
    }

    fn history_banner(&mut self, ui: &mut egui::Ui, errors: &mut Vec<String>) {
        if self.doc.is_time_traveling() {
            ui.colored_label(
                egui::Color32::from_rgb(0xe8, 0xc0, 0x6a),
                format!("Block #{} · Read only", self.doc.viewed_block()),
            );
            if ui.button("back to head").clicked() {
                if let Err(error) = self.doc.set_view(None) {
                    errors.push(error);
                }
            }
            ui.separator();
        }
    }

    fn top_bar(&mut self, ctx: &egui::Context, errors: &mut Vec<String>) {
        egui::TopBottomPanel::top("mantis_top").show(ctx, |ui| {
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("MantisCAD")
                        .strong()
                        .size(16.0)
                        .color(egui::Color32::from_rgb(0x7d, 0x9f, 0xc4)),
                );
                ui.separator();
                self.workspace_controls(ui, errors);
                self.file_menu(ui, errors);
                self.delete_button(ui);
                ui.separator();
                self.identity_controls(ui);
                if !self.viewport.maximized {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let label = if self.show_chain {
                            "Hide chain"
                        } else {
                            "Show chain"
                        };
                        if ui.button(label).clicked() {
                            self.show_chain = !self.show_chain;
                        }
                    });
                }
            });
            ui.horizontal(|ui| self.sync_controls(ui, ctx));
            ui.horizontal(|ui| {
                self.commit_controls(ui, errors);
                ui.separator();
                self.undo_controls(ui, errors);
                self.recovery_button(ui);
                ui.separator();
                self.command_button(ui);
                if !self.viewport.maximized {
                    ui.toggle_value(&mut self.show_nodes, "Nodes");
                    ui.toggle_value(&mut self.show_inspector, "Design")
                        .on_hover_text(
                            "Browse dependencies and edit dimensions, inputs and outputs",
                        );
                }
                let viewport_button = if self.viewport.maximized {
                    "Restore layout"
                } else {
                    "Maximize view"
                };
                if ui
                    .button(viewport_button)
                    .on_hover_text("Toggle the expanded 3D viewport")
                    .clicked()
                {
                    self.viewport.maximized = !self.viewport.maximized;
                }
                self.mesh_controls(ui);
                ui.separator();
                self.history_banner(ui, errors);
                ui.weak(self.stats_label());
            });
            ui.add_space(2.0);
        });
    }

    fn design_controls(&mut self, ui: &mut egui::Ui, errors: &mut Vec<String>) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.show_model, true, "Model");
            ui.selectable_value(&mut self.show_model, false, "Inputs");
        });
        ui.separator();
        if !self.show_model || !self.doc.editable() {
            self.facade = None;
        }
        if let Some(draft) = &mut self.facade {
            if draft.ui(
                ui,
                &mut self.doc,
                &mut self.viewport,
                &mut self.editor.selection,
            ) {
                self.facade = None;
                self.editor.focus_selection(&self.doc);
            }
        } else if self.show_model {
            if ui
                .add_enabled(self.doc.editable(), egui::Button::new("Facade grid…"))
                .clicked()
            {
                self.viewport.cancel_drawing();
                let draft = crate::facade_panel::FacadeDraft::default();
                if self.doc.display_graph().nodes.is_empty() {
                    self.viewport.camera.zoom_to_fit(&draft.bounds(), 1.0);
                }
                self.facade = Some(draft);
            }
            if self
                .design_panel
                .ui(ui, &mut self.doc, &mut self.editor.selection, errors)
            {
                self.editor.focus_selection(&self.doc);
            }
        } else {
            self.editor.inspector_ui(ui, &mut self.doc, errors);
        }
    }

    fn desktop_panels(&mut self, ctx: &egui::Context, errors: &mut Vec<String>) {
        self.top_bar(ctx, errors);
        let show_panels = !self.viewport.maximized;
        if !self.show_inspector {
            self.facade = None;
        }
        if show_panels && self.show_inspector {
            egui::SidePanel::left("mantis_inspector")
                .resizable(true)
                .default_width(245.0)
                .min_width(160.0)
                .max_width(360.0)
                .show(ctx, |ui| self.design_controls(ui, errors));
        }
        if show_panels && self.show_chain {
            egui::SidePanel::right("mantis_chain_panel")
                .resizable(true)
                .default_width(300.0)
                .min_width(200.0)
                .max_width(ctx.screen_rect().width() * 0.42)
                .show(ctx, |ui| {
                    chain_panel::ui(ui, &mut self.doc, &self.log, errors);
                });
        }
        if show_panels && self.show_nodes {
            egui::TopBottomPanel::bottom("mantis_node_editor")
                .resizable(true)
                .default_height((ctx.screen_rect().height() * 0.40).max(160.0))
                .min_height(120.0)
                .max_height(ctx.available_rect().height() * 0.65)
                .frame(egui::Frame::default())
                .show(ctx, |ui| self.editor.ui(ui, &mut self.doc, errors));
        }
    }

    fn workspace_ui(
        &mut self,
        ctx: &egui::Context,
        errors: &mut Vec<String>,
    ) -> Option<ViewportEvent> {
        self.doc.evaluate();
        let compact = compact_layout(ctx.screen_rect().size());
        let show_viewport = if compact {
            self.compact_panels(ctx, errors)
        } else {
            self.desktop_panels(ctx, errors);
            true
        };
        self.history_shortcuts(ctx, errors);
        let selection_changed = self.editor.selection != self.last_selection;
        if self.doc.take_scene_dirty() || selection_changed {
            self.doc.evaluate();
            self.viewport
                .rebuild_scene(&self.doc, &self.editor.selection);
            if selection_changed {
                self.last_selection = self.editor.selection.clone();
            }
        }
        if !show_viewport {
            return None;
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::default())
            .show(ctx, |ui| {
                self.viewport.ui(
                    ui,
                    self.doc.display_graph(),
                    &self.editor.selection,
                    self.doc.editable(),
                    self.facade.as_ref(),
                )
            })
            .inner
    }

    fn dialogs(&mut self, ctx: &egui::Context, errors: &mut Vec<String>) {
        self.obj_export_dialog(ctx);
        self.stl_export_dialog(ctx);
        if self.show_new_workspace {
            let mut open = true;
            egui::Window::new("New workspace")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.label("Workspace name");
                    ui.text_edit_singleline(&mut self.new_workspace_name);
                    if ui.button("Create").clicked() {
                        let name = self.new_workspace_name.clone();
                        match self.create_workspace(&name) {
                            Ok(()) => self.show_new_workspace = false,
                            Err(error) => errors.push(error),
                        }
                    }
                });
            if !open {
                self.show_new_workspace = false;
            }
        }

        if let Some(id) = self.delete_workspace.clone() {
            let mut open = true;
            egui::Window::new("Delete workspace?")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.label("This removes its local snapshot from this device.");
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            self.delete_workspace = None;
                        }
                        if ui.button("Delete").clicked() {
                            if let Err(error) = self.delete_workspace_now(&id) {
                                errors.push(error);
                            }
                            self.delete_workspace = None;
                        }
                    });
                });
            if !open {
                self.delete_workspace = None;
            }
        }

        self.key_backup_dialog(ctx);
        self.workspace_transfer_dialog(ctx, errors);
        self.remote_projects_dialog(ctx, errors);
        self.recovery_dialog(ctx, errors);
    }

    fn obj_export_dialog(&mut self, ctx: &egui::Context) {
        if !self.export_obj_open {
            return;
        }
        let mut open = self.export_obj_open;
        workspace_window(ctx, "Export OBJ", 430.0).open(&mut open).show(ctx, |ui| {
            ui.label("Export all visible meshes as a Wavefront OBJ file.");
            ui.weak("Curves and points are not included. Use ExtrudeCrv, Pipe or PlanarSrf to create meshes. Disable previews to omit objects.");
            #[cfg(not(target_arch = "wasm32"))]
            {
                ui.label("Save path (new file):");
                ui.add(egui::TextEdit::singleline(&mut self.export_obj_path).desired_width(f32::INFINITY));
                if ui.button("Save OBJ").clicked() {
                    let result = crate::commands::visible_mesh_obj(&mut self.doc, &self.viewport.object_visibility).and_then(|payload| {
                        use std::io::Write as _;
                        let path = std::path::PathBuf::from(self.export_obj_path.trim());
                        if path.as_os_str().is_empty() { return Err("Enter a file path.".into()); }
                        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path)
                            .map_err(|e| format!("Cannot create {}: {e}. Choose a new filename.", path.display()))?;
                        file.write_all(payload.as_bytes()).and_then(|_| file.sync_all()).map_err(|e| format!("Cannot save OBJ: {e}"))?;
                        Ok(format!("Saved {} ({}).", path.display(), format_bytes(payload.len())))
                    });
                    self.export_obj_status = result.unwrap_or_else(|error| error);
                }
            }
            #[cfg(target_arch = "wasm32")]
            if ui.button("Download OBJ").clicked() {
                self.export_obj_status = match crate::commands::visible_mesh_obj(&mut self.doc, &self.viewport.object_visibility).and_then(|payload| crate::commands::download_obj(&payload)) {
                    Ok(()) => "Download started: mantis-model.obj".into(),
                    Err(error) => error,
                };
            }
            if ui.button("Copy OBJ text").clicked() {
                match crate::commands::visible_mesh_obj(&mut self.doc, &self.viewport.object_visibility) {
                    Ok(payload) => { ui.ctx().copy_text(payload); self.export_obj_status = "OBJ copied to clipboard.".into(); }
                    Err(error) => self.export_obj_status = error,
                }
            }
            if !self.export_obj_status.is_empty() { ui.label(&self.export_obj_status); }
        });
        self.export_obj_open = open;
    }

    fn stl_export_dialog(&mut self, ctx: &egui::Context) {
        if !self.export_stl_open {
            return;
        }
        let mut open = self.export_stl_open;
        workspace_window(ctx, "Export STL", 410.0).open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.export_stl_encoding, StlEncoding::Binary, "Binary");
                    ui.selectable_value(&mut self.export_stl_encoding, StlEncoding::Ascii, "ASCII");
                });
                ui.weak("STL stores triangles without a unit. Use the same units when importing into another app.");
                #[cfg(not(target_arch = "wasm32"))]
                {
                    ui.label("New file path");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.export_stl_path)
                            .desired_width(f32::INFINITY),
                    );
                    if ui.button("Save STL").clicked() {
                        let path = std::path::Path::new(self.export_stl_path.trim());
                        let result = crate::commands::visible_mesh_stl(
                            &mut self.doc,
                            &self.viewport.object_visibility,
                            self.export_stl_encoding,
                        )
                        .and_then(|payload| {
                            if path.as_os_str().is_empty() {
                                return Err("Enter a file path.".into());
                            }
                            crate::cad_io::write_new(path, &payload)
                                .map_err(|error| format!("Cannot save {}: {error}", path.display()))?;
                            Ok(format!("Saved {} ({}).", path.display(), format_bytes(payload.len())))
                        });
                        self.export_stl_status = result.unwrap_or_else(|error| error);
                    }
                }
                #[cfg(target_arch = "wasm32")]
                if ui.button("Download STL").clicked() {
                    let filename = "mantis-model.stl";
                    let result = crate::commands::visible_mesh_stl(
                        &mut self.doc,
                        &self.viewport.object_visibility,
                        self.export_stl_encoding,
                    )
                    .and_then(|payload| crate::commands::download_bytes(&payload, filename));
                    self.export_stl_status = match result {
                        Ok(()) => format!("Download started: {filename}"),
                        Err(error) => error,
                    };
                }
                if !self.export_stl_status.is_empty() {
                    ui.label(&self.export_stl_status);
                }
            });
        self.export_stl_open = open;
    }

    fn remote_projects_dialog(&mut self, ctx: &egui::Context, errors: &mut Vec<String>) {
        if !self.show_remote_projects {
            return;
        }
        let mut open = true;
        let mut selected: Option<(String, String)> = None;
        workspace_window(ctx, "Open remote project", 520.0)
            .open(&mut open)
            .show(ctx, |ui| {
                let endpoint = if self.sync.url.trim().is_empty() {
                    "this site"
                } else {
                    self.sync.url.trim()
                };
                ui.label(format!(
                    "{} public project(s) at {endpoint}",
                    self.remote_projects.len()
                ));
                if self.remote_projects.is_empty() {
                    ui.weak("No active public projects were returned.");
                }
                egui::ScrollArea::vertical()
                    .max_height(360.0)
                    .show(ui, |ui| {
                        for project in &self.remote_projects {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.set_max_width((ui.available_width() - 72.0).max(100.0));
                                    ui.strong(&project.title);
                                    ui.weak(format!(
                                        "{} · {} blocks · chain v{}{}",
                                        project.project_id,
                                        project.state.len,
                                        project.chain_format_version,
                                        if project.archived { " · archived" } else { "" }
                                    ));
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .add_enabled(
                                                !project.archived,
                                                egui::Button::new("Open"),
                                            )
                                            .clicked()
                                        {
                                            selected = Some((
                                                project.project_id.to_string(),
                                                project.title.clone(),
                                            ));
                                        }
                                    },
                                );
                            });
                            ui.separator();
                        }
                    });
                if ui.button("Refresh").clicked() {
                    self.sync.start_projects(ctx);
                    self.show_remote_projects = false;
                }
            });
        if let Some((project_id, title)) = selected {
            let server_url = self.sync.url.clone();
            match self.create_workspace(&title) {
                Ok(()) => {
                    self.remote_attached = true;
                    self.sync.url = server_url;
                    self.sync.project_id = project_id;
                    self.sync.last_info = None;
                    self.show_remote_projects = false;
                    self.sync.start_pull(ctx);
                }
                Err(error) => errors.push(error),
            }
        }
        if !open {
            self.show_remote_projects = false;
        }
    }

    fn import_workspace_file(&mut self, payload: &[u8]) -> Result<(), String> {
        self.import_snapshot(crate::workspace_file::decode(payload)?)?;
        self.toast(
            format!(
                "Opened {}. Previous workspace retained.",
                self.workspace_name
            ),
            false,
        );
        Ok(())
    }

    fn open_tower_example(&mut self) -> Result<(), String> {
        let mut example =
            crate::workspace_file::decode(include_bytes!("../../../examples/demo-chain.json"))?;
        example.id = next_workspace_id(&self.catalog);
        example.name = "Twisted tower".into();
        let mut copy = 2;
        while self
            .catalog
            .workspaces
            .iter()
            .any(|workspace| workspace.name == example.name)
        {
            example.name = format!("Twisted tower {copy}");
            copy += 1;
        }
        self.import_snapshot(example)?;
        self.log_line(&format!(
            "Opened {} in a new workspace.",
            self.workspace_name
        ));
        self.show_inspector = true;
        self.show_model = true;
        self.compact_pane = CompactPane::Design;
        Ok(())
    }

    fn import_snapshot(&mut self, mut snapshot: WorkspaceSnapshotV1) -> Result<(), String> {
        // Validate replay before modifying the catalog or leaving the current workspace.
        let identity =
            Identity::from_secret_hex(&self.doc.identity.name, &self.doc.identity.secret_hex())
                .map_err(|error| format!("Cannot restore signing identity: {error}"))?;
        Document::restore(
            identity,
            snapshot.chain.clone(),
            snapshot.pending.clone(),
            snapshot.recovery_ops.clone(),
            None,
        )?;
        if self
            .catalog
            .workspaces
            .iter()
            .any(|workspace| workspace.id == snapshot.id)
        {
            snapshot.id = next_workspace_id(&self.catalog);
            snapshot.name = format!(
                "{} import",
                snapshot.name.chars().take(113).collect::<String>()
            );
        }
        let id = snapshot.id.clone();
        self.catalog.workspaces.push(snapshot);
        if let Err(error) = self.switch_workspace(&id) {
            self.catalog
                .workspaces
                .retain(|workspace| workspace.id != id);
            return Err(error);
        }
        // Portable files do not carry a camera. Wait for the actual panel sizes.
        self.viewport.request_fit();
        self.editor.request_fit();
        Ok(())
    }

    fn save_workspace_file(&mut self, errors: &mut Vec<String>) {
        self.doc.end_gesture();
        let result = crate::workspace_file::encode(&self.snapshot(true))
            .and_then(|payload| crate::workspace_file::save(&payload, &self.workspace_name));
        match result {
            Ok(Some(message)) => self.toast(message, false),
            Ok(None) => {}
            Err(error) => errors.push(error),
        }
    }

    fn export_dxf(&mut self) -> Result<(), String> {
        let (payload, omitted) =
            crate::commands::visible_dxf(&mut self.doc, &self.viewport.object_visibility)?;
        let filename = "mantis-drawing.dxf";
        #[cfg(not(target_arch = "wasm32"))]
        let mut status = {
            let Some(path) = rfd::FileDialog::new()
                .set_title("Export DXF drawing")
                .add_filter("DXF drawing", &["dxf"])
                .set_file_name(filename)
                .save_file()
            else {
                return Ok(());
            };
            crate::cad_io::write_new(&path, payload.as_bytes())
                .map_err(|error| format!("Cannot save {}: {error}", path.display()))?;
            format!("Saved {}.", path.display())
        };
        #[cfg(target_arch = "wasm32")]
        let mut status = {
            crate::commands::download_text(&payload, filename)?;
            format!("Downloading {filename}.")
        };
        if omitted > 0 {
            status.push_str(&format!(
                " Skipped {omitted} visible mesh or annotation objects."
            ));
        }
        self.toast(status, false);
        Ok(())
    }

    fn import_local_file(&mut self, file: LocalFile) -> Result<(), String> {
        match file.kind {
            LocalFileKind::Workspace => self.import_workspace_file(&file.bytes),
            LocalFileKind::Geometry {
                format,
                workspace_id,
            } => {
                if self.catalog.active_id != workspace_id {
                    return Err(
                        "The workspace changed. Open the file again in its destination workspace."
                            .into(),
                    );
                }
                let result = crate::commands::import_geometry_file(
                    &mut self.doc,
                    format,
                    &file.name,
                    &file.bytes,
                )?;
                self.editor.selection = result.selection;
                self.editor.focus_selection(&self.doc);
                self.toast(result.message, false);
                Ok(())
            }
        }
    }

    fn workspace_file_actions(&mut self, ctx: &egui::Context, errors: &mut Vec<String>) {
        for result in self.workspace_files.drain() {
            if let Err(error) = result.and_then(|file| self.import_local_file(file)) {
                errors.push(error);
            }
        }
        for file in ctx.input(|input| input.raw.dropped_files.clone()) {
            let name = file
                .path
                .as_deref()
                .and_then(std::path::Path::file_name)
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or(file.name);
            let lower = name.to_ascii_lowercase();
            let kind = if lower.ends_with(".mantis") || lower.ends_with(".json") {
                LocalFileKind::Workspace
            } else {
                let Some(format) = lower
                    .rsplit_once('.')
                    .and_then(|(_, extension)| GeometryImportFormat::from_extension(extension))
                else {
                    continue;
                };
                LocalFileKind::Geometry {
                    format,
                    workspace_id: self.catalog.active_id.clone(),
                }
            };
            let result = if let Some(bytes) = file.bytes {
                Ok(LocalFile { kind, name, bytes })
            } else {
                #[cfg(not(target_arch = "wasm32"))]
                {
                    file.path
                        .ok_or_else(|| "Dropped file has no path".into())
                        .and_then(|path| LocalFile::read(&path, kind))
                }
                #[cfg(target_arch = "wasm32")]
                {
                    Err("Dropped file has no readable content".into())
                }
            };
            if let Err(error) = result.and_then(|file| self.import_local_file(file)) {
                errors.push(error);
            }
        }
        let open = ctx.input_mut(|input| {
            input.consume_shortcut(&egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND,
                egui::Key::O,
            ))
        });
        let save = ctx.input_mut(|input| {
            input.consume_shortcut(&egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND,
                egui::Key::S,
            ))
        });
        if open {
            if let Err(error) = self.workspace_files.open(ctx, LocalFileKind::Workspace) {
                errors.push(error);
            }
        }
        if save {
            self.save_workspace_file(errors);
        }
    }

    fn workspace_transfer_dialog(&mut self, ctx: &egui::Context, errors: &mut Vec<String>) {
        if !self.transfer_dialog.open {
            return;
        }
        let mut open = true;
        workspace_window(ctx, "Mantis workspace file", 560.0).open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    "Portable .mantis JSON includes chain, pending work, recovery ops and a validated remote anchor. It never includes your signing key.",
                );
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Export active workspace").clicked() {
                        self.doc.end_gesture();
                        let result = crate::workspace_file::encode(&self.snapshot(true));
                        match result {
                            Ok(payload) => {
                                self.transfer_dialog.payload = payload;
                                self.transfer_dialog.error.clear();
                            }
                            Err(error) => self.transfer_dialog.error = error,
                        }
                    }
                    if ui.button("Import pasted workspace").clicked() {
                        let payload = self.transfer_dialog.payload.clone();
                        let result = self.import_workspace_file(payload.as_bytes());
                        match result {
                            Ok(()) => {
                                self.transfer_dialog.error.clear();
                                self.transfer_dialog.open = false;
                            }
                            Err(error) => {
                                self.transfer_dialog.error = error.clone();
                                errors.push(error);
                            }
                        }
                    }
                    if ui.button("Copy").clicked() {
                        ui.ctx().copy_text(self.transfer_dialog.payload.clone());
                    }
                });
                ui.add(
                    egui::TextEdit::multiline(&mut self.transfer_dialog.payload)
                        .desired_rows(14)
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .hint_text("paste JSON here or save exported text as project.mantis"),
                );
                if !self.transfer_dialog.error.is_empty() {
                    ui.colored_label(egui::Color32::LIGHT_RED, &self.transfer_dialog.error);
                }
            });
        if !open {
            self.transfer_dialog.open = false;
        }
    }

    fn key_backup_dialog(&mut self, ctx: &egui::Context) {
        if !self.key_dialog.open {
            return;
        }
        let mut open = true;
        workspace_window(ctx, "Signing key backup", 520.0)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(format!("Public key: {}", self.doc.identity.public_hex()));
                ui.label("Use at least 8 characters. The password is never saved.");
                ui.add(
                    egui::TextEdit::singleline(&mut self.key_dialog.password)
                        .password(true)
                        .hint_text("backup password"),
                );
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Create encrypted backup").clicked() {
                        match key_backup::export(&self.doc.identity, &self.key_dialog.password) {
                            Ok(payload) => {
                                self.key_dialog.payload = payload;
                                self.key_dialog.error.clear();
                                self.key_dialog.generated_for =
                                    Some(self.doc.identity.public_hex());
                                self.key_dialog.password.clear();
                            }
                            Err(error) => self.key_dialog.error = error,
                        }
                    }
                    if ui
                        .add_enabled(!self.sync.busy(), egui::Button::new("Import pasted backup"))
                        .clicked()
                    {
                        match key_backup::import(
                            &self.key_dialog.payload,
                            &self.key_dialog.password,
                        ) {
                            Ok(identity) => {
                                self.catalog_durability.require_durable_save();
                                self.doc.identity = identity;
                                self.key_dialog.error.clear();
                                self.key_dialog.password.clear();
                                self.catalog.settings.key_backup_confirmed = false;
                                self.key_dialog.generated_for = None;
                                self.sync.last_info = None;
                                self.persist_now();
                            }
                            Err(error) => self.key_dialog.error = error,
                        }
                    }
                    if ui
                        .add_enabled(
                            !self.key_dialog.payload.is_empty(),
                            egui::Button::new("Copy"),
                        )
                        .clicked()
                    {
                        ui.ctx().copy_text(self.key_dialog.payload.clone());
                        if generated_backup_matches(
                            &self.key_dialog,
                            &self.doc.identity.public_hex(),
                        ) {
                            self.catalog.settings.key_backup_confirmed = true;
                        }
                    }
                });
                let payload_response = ui.add(
                    egui::TextEdit::multiline(&mut self.key_dialog.payload)
                        .desired_rows(10)
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .hint_text("paste or save this JSON as a .mantis-key file"),
                );
                if payload_response.changed() {
                    self.key_dialog.generated_for = None;
                }
                let generated_for_current =
                    generated_backup_matches(&self.key_dialog, &self.doc.identity.public_hex());
                if ui
                    .add_enabled(
                        generated_for_current,
                        egui::Button::new("I saved this encrypted backup"),
                    )
                    .clicked()
                {
                    self.catalog.settings.key_backup_confirmed = true;
                }
                if self.catalog.settings.key_backup_confirmed {
                    ui.colored_label(egui::Color32::LIGHT_GREEN, "backup saved ✓");
                } else {
                    ui.colored_label(
                        egui::Color32::from_rgb(0xe8, 0xc0, 0x6a),
                        "backup is not yet confirmed",
                    );
                }
                if !self.key_dialog.error.is_empty() {
                    ui.colored_label(egui::Color32::LIGHT_RED, &self.key_dialog.error);
                }
            });
        if !open {
            self.key_dialog.open = false;
            self.key_dialog.password.clear();
        }
    }

    fn recovery_dialog(&mut self, ctx: &egui::Context, errors: &mut Vec<String>) {
        if !self.show_recovery {
            return;
        }
        let mut open = true;
        workspace_window(ctx, "Conflict recovery", 520.0).open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    "These operations did not apply after Pull. They remain stored until you retry or explicitly clear them.",
                );
                if ui.button("Retry all atomically").clicked() {
                    let ops = self.doc.recovery_ops.clone();
                    match self.doc.apply_ops(ops) {
                        Ok(_) => {
                            self.doc.recovery_ops.clear();
                            self.show_recovery = false;
                        }
                        Err(error) => errors.push(format!("recovery retry failed: {error}")),
                    }
                }
                let json = serde_json::to_string_pretty(&self.doc.recovery_ops)
                    .unwrap_or_else(|_| "[]".into());
                if ui.button("Copy recovery JSON").clicked() {
                    ui.ctx().copy_text(json.clone());
                }
                egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    ui.monospace(json);
                });
                ui.separator();
                if ui.button("Clear recovery operations").clicked() {
                    self.doc.recovery_ops.clear();
                    self.show_recovery = false;
                }
            });
        if !open {
            self.show_recovery = false;
        }
    }

    fn storage_gate(&mut self, ctx: &egui::Context) -> bool {
        if !self.storage_ready {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.centered_and_justified(|ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Opening durable workspaces…");
                    });
                });
            });
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
            return false;
        }
        let Some(raw) = self.corrupt_catalog.clone() else {
            return true;
        };
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Workspace recovery required");
            ui.label("The saved catalog failed validation and has not been overwritten.");
            if ui.button("Copy original catalog JSON").clicked() {
                ui.ctx().copy_text(raw.clone());
            }
            if ui
                .button("Start fresh after copying recovery data")
                .clicked()
            {
                self.corrupt_catalog = None;
                self.persist_now();
            }
            egui::ScrollArea::vertical()
                .max_height(300.0)
                .show(ui, |ui| {
                    ui.monospace(&raw);
                });
        });
        false
    }

    fn stats_label(&self) -> String {
        let chain_bytes = self.doc.chain_byte_size();
        let geometry_bytes = self.viewport.geometry_bytes();
        format!(
            "{} blocks · {} committed ops · {} committed data · {} preview geometry",
            self.doc.chain.len(),
            self.doc.chain_total_ops(),
            format_bytes(chain_bytes),
            format_bytes(geometry_bytes),
        )
    }
}

impl eframe::App for MantisApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        #[cfg(target_arch = "wasm32")]
        {
            let ratio = ctx.native_pixels_per_point().unwrap_or(1.0);
            let size = (ctx.screen_rect().size(), ratio);
            if self.checked_canvas.replace(size) != Some(size) && crate::correct_canvas_scale(ratio)
            {
                ctx.request_repaint();
                return;
            }
        }
        self.now = ctx.input(|input| input.time);
        self.process_persistence();
        if !self.storage_gate(ctx) {
            self.show_toasts(ctx);
            return;
        }
        let mut errors = Vec::new();
        self.workspace_file_actions(ctx, &mut errors);

        self.sync.public_key = self.doc.identity.public_hex();
        self.sync.local_chain_format = self.doc.chain.format_version().unwrap_or(1);
        self.process_sync(ctx);
        if self.remote_attached && self.remote_connection_confirmed && self.sync.auto_pull {
            if !self.sync.busy() && self.now - self.sync.last_auto_pull >= REMOTE_CHECK_PERIOD {
                self.sync.last_auto_pull = self.now;
                self.quiet_flow = true;
                self.sync.start_check(ctx);
            }
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }

        self.commands.shortcut(ctx);
        match self.workspace_ui(ctx, &mut errors) {
            Some(ViewportEvent::FacadePoint(point)) => {
                if let Some(draft) = &mut self.facade {
                    draft.pick(point);
                    ctx.request_repaint();
                }
            }
            Some(ViewportEvent::OpenTower) => {
                if let Err(error) = self.open_tower_example() {
                    errors.push(error);
                }
                ctx.request_repaint();
            }
            Some(ViewportEvent::Select { node, additive }) => {
                if !additive {
                    self.editor.selection.clear();
                }
                if let Some(node) = node {
                    let objects = self.viewport.picked_group(self.doc.display_graph(), node);
                    if additive && self.editor.selection.contains(&node) {
                        self.editor.selection.retain(|id| !objects.contains(id));
                    } else {
                        self.editor.selection.extend(objects);
                    }
                }
                self.editor.focus_selection(&self.doc);
                ctx.request_repaint();
            }
            Some(ViewportEvent::Draw(action)) => {
                let selection = action.sources().cloned().unwrap_or_default();
                let keep_selection = action.preserves_selection();
                let layer = self.viewport.active_layer(&self.doc.graph);
                match crate::commands::execute_viewport_command(
                    &mut self.doc,
                    &selection,
                    &action.command(),
                    self.viewport.construction_plane(),
                    layer,
                ) {
                    Ok(result) => {
                        self.editor.selection = if keep_selection {
                            selection
                        } else {
                            result.selection
                        };
                        self.editor.focus_selection(&self.doc);
                        self.toast(result.message, false);
                        ctx.request_repaint();
                    }
                    Err(error) => self.toast(error, true),
                }
            }
            Some(ViewportEvent::RestoreSelection(selection)) => {
                self.editor.selection = selection;
                self.editor.focus_selection(&self.doc);
                ctx.request_repaint();
            }
            Some(ViewportEvent::SetLayerVisibility { layer, visible }) => {
                match self.viewport.set_layer_visibility(
                    &mut self.doc,
                    &self.editor.selection,
                    layer,
                    visible,
                ) {
                    Ok((selection, message)) => {
                        self.editor.selection = selection;
                        self.editor.focus_selection(&self.doc);
                        self.toast(message, false);
                        ctx.request_repaint();
                    }
                    Err(error) => self.toast(error, true),
                }
            }
            Some(ViewportEvent::InvalidDraw(error)) => self.toast(error.to_owned(), true),
            None => {}
        }

        let pointer_down = ctx.input(|input| input.pointer.any_down());
        let has_focus = ctx.memory(|memory| memory.focused().is_some());
        if self.doc.gesture_active() && !pointer_down && !has_focus {
            self.doc.end_gesture();
        }

        self.dialogs(ctx, &mut errors);
        if !pointer_down {
            self.selection_history.record(&self.editor.selection);
        }
        if let Some(result) = self.commands.ui(
            ctx,
            &mut self.doc,
            &self.editor.selection,
            &self.selection_history.previous,
            &mut self.viewport,
        ) {
            self.editor.selection = result.selection;
            self.editor.focus_selection(&self.doc);
            self.toast(result.message, false);
            ctx.request_repaint();
        }
        for error in errors {
            self.toast(error, true);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let empty_before_import = self.doc.graph.nodes.is_empty();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(selection) = self.cad_io.ui(
            ctx,
            &mut self.doc,
            &self.editor.selection,
            &self.catalog.active_id,
            self.viewport.construction_plane(),
        ) {
            self.editor.selection = selection;
            self.editor.focus_selection(&self.doc);
            if empty_before_import {
                self.viewport.request_fit();
            }
            ctx.request_repaint();
        }
        if !pointer_down {
            self.selection_history.record(&self.editor.selection);
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.delivery.ui(ctx, &mut self.doc);
        self.autosave(ctx);
        self.show_toasts(ctx);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.doc.end_gesture();
        let legacy_secret = legacy_secret_for_save(
            self.catalog_durability.durable_catalog_confirmed,
            self.storage_ready,
            self.storage_disabled,
            self.corrupt_catalog.is_some(),
            &self.doc.identity.secret_hex(),
        );
        self.persist_framework_state();
        storage.set_string(K_NAME, self.doc.identity.name.clone());
        storage.set_string(K_SECRET, legacy_secret);
        storage.set_string(K_URL, self.sync.url.clone());
        storage.set_string(K_AUTO, if self.sync.auto_pull { "1" } else { "0" }.into());
    }

    fn on_exit(&mut self, gl: Option<&glow::Context>) {
        self.doc.end_gesture();
        self.persist_framework_state();
        if let Some(gl) = gl {
            viewport::destroy_gl(&self.viewport.shared, gl);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn default_mesh_export_path(filename: &str) -> String {
    if let Some(user_directory) = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(std::path::PathBuf::from)
    {
        let downloads = user_directory.join("Downloads");
        let directory = if downloads.is_dir() {
            downloads
        } else {
            user_directory
        };
        return directory.join(filename).to_string_lossy().into_owned();
    }
    filename.into()
}

fn workspace_window<'a>(ctx: &egui::Context, title: &'static str, width: f32) -> egui::Window<'a> {
    let screen = ctx.screen_rect().size();
    let window = egui::Window::new(title);
    if compact_layout(screen) {
        let size = (screen - egui::vec2(36.0, 72.0))
            .clamp(egui::vec2(160.0, 60.0), egui::vec2(width, 520.0));
        window
            .id(egui::Id::new(("compact_window", title)))
            .anchor(egui::Align2::CENTER_TOP, [0.0, 8.0])
            .fixed_size(size)
            .collapsible(false)
            .vscroll(true)
    } else {
        window.default_width(width)
    }
}

fn nonempty_name(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        "Untitled".into()
    } else {
        trimmed.chars().take(80).collect()
    }
}

fn next_workspace_id(catalog: &WorkspaceCatalogV1) -> String {
    let prefix = format!("workspace-{}", now_ms());
    if !catalog
        .workspaces
        .iter()
        .any(|workspace| workspace.id == prefix)
    {
        return prefix;
    }
    for suffix in 2.. {
        let id = format!("{prefix}-{suffix}");
        if !catalog
            .workspaces
            .iter()
            .any(|workspace| workspace.id == id)
        {
            return id;
        }
    }
    unreachable!()
}

fn remote_info_from_anchor(anchor: &RemoteAnchorV1) -> Option<RemoteInfo> {
    if anchor.last_synced_head.is_empty() {
        return None;
    }
    Some(RemoteInfo {
        api_version: 2,
        chain_format_version: anchor.chain_format_version,
        project_id: anchor.project_id.clone(),
        chain_id: anchor.chain_id.clone(),
        genesis_hash: anchor.genesis_hash.clone(),
        len: anchor.last_synced_len,
        head: anchor.last_synced_head.clone(),
        access: anchor.access,
    })
}

fn restore_camera(viewport: &mut ViewportPanel, metadata: &CameraMetadataV1) {
    viewport.camera = metadata.into();
    viewport.clear_construction_plane_history();
    viewport.cancel_drawing();
}

fn legacy_secret_for_save(
    durable_catalog_confirmed: bool,
    storage_ready: bool,
    storage_disabled: bool,
    catalog_corrupt: bool,
    secret: &str,
) -> String {
    // Once the durable catalog is authoritative, erase the legacy eframe
    // duplicate. Keep it only while migration has not completed or recovery
    // is required, so a storage failure cannot destroy the sole usable key.
    if durable_catalog_confirmed && storage_ready && !storage_disabled && !catalog_corrupt {
        String::new()
    } else {
        secret.to_owned()
    }
}

fn generated_backup_matches(dialog: &KeyBackupDialog, public_key: &str) -> bool {
    !dialog.payload.is_empty() && dialog.generated_for.as_deref() == Some(public_key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mantis_graph::{GraphOp, ParamValue};

    #[test]
    fn text_fonts_cover_hangul_in_ui_and_annotations() {
        let context = egui::Context::default();
        install_text_fonts(&context);
        let _ = context.run(egui::RawInput::default(), |context| {
            context.fonts(|fonts| {
                for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                    let font = egui::FontId::new(14.0, family);
                    assert!(fonts.has_glyphs(&font, "검토 필요"));
                }
            });
        });
    }

    #[test]
    fn previous_selection_survives_deselection_and_updates_when_groups_change() {
        let mut history = SelectionHistory::default();
        let first = BTreeSet::from([NodeId(1), NodeId(2)]);
        let second = BTreeSet::from([NodeId(3)]);
        history.record(&first);
        assert!(history.previous.is_empty());
        history.record(&second);
        assert_eq!(history.previous, first);
        history.record(&BTreeSet::new());
        assert_eq!(history.previous, second);
        history.record(&BTreeSet::new());
        assert_eq!(history.previous, second);
        history.record(&first);
        assert_eq!(history.previous, second);
    }

    fn memory_app() -> MantisApp {
        let mut app =
            MantisApp::with_identity(Identity::generate("test"), DEFAULT_SERVER_URL.into(), false);
        // Exercise unavailable persistence without writing to the user's store.
        app.storage_disabled = true;
        app.doc
            .apply_op(GraphOp::AddNode {
                id: NodeId(1),
                type_name: "number_slider".into(),
                pos: (0.0, 0.0),
            })
            .unwrap();
        app
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn framework_save_reuses_the_catalog_write_for_the_same_snapshot() {
        let mut app = memory_app();
        let directory = std::env::temp_dir().join(format!(
            "mantis-framework-save-{}",
            crate::util::new_node_id()
        ));
        std::fs::create_dir(&directory).unwrap();
        app.persistence = Persistence::for_test(directory.join("catalog.json"));
        app.storage_ready = true;
        app.storage_disabled = false;

        app.persist_now();
        assert!(app.catalog_durability.is_latest(1));
        app.persist_framework_state();
        assert!(app.catalog_durability.is_latest(1));

        app.doc
            .set_param(NodeId(1), "value", ParamValue::Number(7.0))
            .unwrap();
        app.persist_framework_state();
        assert!(app.catalog_durability.is_latest(2));
        assert!(app.catalog_durability.durable_catalog_confirmed);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn tower_example_is_editable_and_leaves_the_original_workspace_intact() {
        let mut app = memory_app();
        let original = app.catalog.active_id.clone();
        let key = app.doc.identity.public_hex();
        app.doc
            .param_drag(NodeId(1), "value", ParamValue::Number(7.0));
        let original_graph = app.doc.graph.clone();
        app.doc
            .recovery_ops
            .push(GraphOp::RemoveNode { id: NodeId(99) });
        let recovery = app.doc.recovery_ops.clone();
        app.open_tower_example().unwrap();
        assert_ne!(app.catalog.active_id, original);
        assert_eq!(app.doc.identity.public_hex(), key);
        assert!(!app.remote_attached);
        assert!(app.doc.pending.is_empty() && app.doc.recovery_ops.is_empty());
        assert_eq!(app.doc.chain.len(), 3);
        app.doc.chain.validate().unwrap();
        let tower = app.doc.graph.clone();
        let levels = tower
            .nodes
            .iter()
            .find(|(_, n)| n.params.get("label").and_then(ParamValue::as_text) == Some("levels"))
            .unwrap()
            .0;
        assert_eq!(
            tower.nodes[levels].params["value"],
            ParamValue::Number(12.0)
        );
        app.doc
            .set_param(*levels, "value", ParamValue::Number(18.0))
            .unwrap();
        assert_ne!(app.doc.graph, tower);
        app.doc.undo_pending().unwrap();
        assert_eq!(app.doc.graph, tower);

        let first_example = app.catalog.active_id.clone();
        app.open_tower_example().unwrap();
        assert_ne!(app.catalog.active_id, first_example);
        assert_eq!(app.workspace_name, "Twisted tower 2");
        app.switch_workspace(&original).unwrap();
        assert_eq!(app.doc.identity.public_hex(), key);
        assert_eq!(app.doc.graph, original_graph);
        assert_eq!(app.doc.recovery_ops, recovery);
    }

    #[test]
    fn narrow_workspace_keeps_the_model_visible_and_restores_desktop_panels() {
        let mut app = memory_app();
        app.open_tower_example().unwrap();
        let ctx = egui::Context::default();
        let mut errors = Vec::new();
        let original = app.doc.graph.clone();
        app.show_chain = false;
        for (width, height) in [
            (390.0, 844.0),
            (844.0, 390.0),
            (320.0, 540.0),
            (1280.0, 720.0),
        ] {
            let size = egui::vec2(width, height);
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            for pane in [
                CompactPane::View,
                CompactPane::Design,
                CompactPane::History,
                CompactPane::Graph,
                CompactPane::Project,
            ] {
                app.compact_pane = pane;
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        app.workspace_ui(ctx, &mut errors);
                    },
                );
                let viewport = output.shapes.iter().find_map(|shape| match &shape.shape {
                    egui::Shape::Callback(callback) => Some(callback.rect),
                    _ => None,
                });
                if compact_layout(size) && matches!(pane, CompactPane::Graph | CompactPane::Project)
                {
                    assert!(viewport.is_none());
                } else {
                    let rect = viewport.expect("3D view");
                    assert!(
                        screen.contains_rect(rect)
                            && rect.width() >= 240.0
                            && rect.height() >= 120.0,
                        "{rect:?} in {screen:?}"
                    );
                }
                assert!(errors.is_empty(), "{errors:?}");
                assert!(!app.show_chain && app.show_inspector && !app.viewport.maximized);
            }
        }
        assert_eq!(app.doc.graph, original);
        assert!(app.doc.pending.is_empty());
    }

    #[test]
    fn workspace_transfer_keeps_copy_and_close_controls_on_a_small_screen() {
        let mut app = memory_app();
        let ctx = egui::Context::default();
        app.transfer_dialog.open = true;
        let mut errors = Vec::new();
        for size in [egui::vec2(320.0, 540.0), egui::vec2(844.0, 390.0)] {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            let mut frame = || {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        app.workspace_transfer_dialog(ctx, &mut errors);
                    },
                )
            };
            frame();
            frame();
            let output = frame();
            let id = egui::Id::new(("compact_window", "Mantis workspace file"));
            let window = ctx.memory(|m| m.area_rect(id)).unwrap();
            assert!(screen.contains_rect(window), "{window:?} on {screen:?}");
            assert!(output.shapes.iter().any(|shape| {
                if let egui::Shape::Text(text) = &shape.shape {
                    return text.galley.text() == "Copy"
                        && shape
                            .clip_rect
                            .intersect(screen)
                            .contains_rect(text.visual_bounding_rect());
                }
                false
            }));
        }
        assert!(errors.is_empty());
    }

    #[test]
    fn workspace_layout_restores_panels_and_discards_unfinished_placement() {
        let mut app = memory_app();
        let first = app.catalog.active_id.clone();
        assert!(app.show_inspector && !app.show_nodes && !app.show_chain);
        app.show_nodes = true;
        app.show_chain = true;
        app.show_inspector = false;
        app.facade = Some(Default::default());
        app.create_workspace("Second").unwrap();
        assert!(app.show_inspector && !app.show_nodes && !app.show_chain);
        assert!(app.facade.is_none());
        app.switch_workspace(&first).unwrap();
        assert!(!app.show_inspector && app.show_nodes && app.show_chain);
        let previous: ViewMetadataV1 = serde_json::from_str(r#"{"show_chain":false}"#).unwrap();
        assert!(previous.show_nodes && previous.show_design && !previous.show_chain);
    }

    #[test]
    fn opening_file_keeps_existing_workspace_key_and_recovery_work() {
        let mut app = memory_app();
        let previous_id = app.catalog.active_id.clone();
        let secret = app.doc.identity.secret_hex();
        app.doc
            .set_param(NodeId(1), "value", ParamValue::Number(7.0))
            .unwrap();
        let previous_graph = app.doc.graph.clone();
        let mut imported = app.snapshot(false);
        imported.name = "Imported workspace".into();
        imported.pending.push(GraphOp::SetParam {
            id: NodeId(1),
            key: "value".into(),
            value: ParamValue::Number(23.0),
        });
        imported
            .recovery_ops
            .push(GraphOp::RemoveNode { id: NodeId(99) });
        let payload = crate::workspace_file::encode(&imported).unwrap();
        app.import_workspace_file(payload.as_bytes()).unwrap();
        assert_ne!(app.catalog.active_id, previous_id);
        assert_eq!(app.doc.identity.secret_hex(), secret);
        assert_eq!(app.doc.pending, imported.pending);
        assert_eq!(app.doc.recovery_ops, imported.recovery_ops);
        app.switch_workspace(&previous_id).unwrap();
        assert_eq!(app.doc.graph, previous_graph);
    }

    #[test]
    fn invalid_file_leaves_active_workspace_and_live_gesture_untouched() {
        let mut app = memory_app();
        let previous_id = app.catalog.active_id.clone();
        app.doc
            .param_drag(NodeId(1), "value", ParamValue::Number(9.0));
        let graph = app.doc.graph.clone();
        let workspace_count = app.catalog.workspaces.len();
        assert!(app.import_workspace_file(b"invalid workspace").is_err());
        assert_eq!(app.doc.graph, graph);
        assert_eq!(app.catalog.active_id, previous_id);
        assert_eq!(app.catalog.workspaces.len(), workspace_count);
        assert!(app.doc.gesture_active());
    }

    #[test]
    fn colliding_import_with_maximum_name_length_can_be_exported_again() {
        let mut app = memory_app();
        let mut imported = app.snapshot(false);
        imported.name = "가".repeat(120);
        let payload = crate::workspace_file::encode(&imported).unwrap();
        app.import_workspace_file(payload.as_bytes()).unwrap();
        assert_eq!(app.workspace_name.chars().count(), 120);
        assert!(app.workspace_name.ends_with(" import"));
        let exported = crate::workspace_file::encode(&app.snapshot(false)).unwrap();
        crate::workspace_file::decode(exported.as_bytes()).unwrap();
    }

    #[test]
    fn workspace_transitions_preserve_live_edits_without_durable_storage() {
        let mut app = memory_app();
        let first_id = app.catalog.active_id.clone();
        app.viewport.surface_display = viewport::SurfaceDisplay::Wireframe;
        app.viewport.maximize_command(&["on"]).unwrap();
        app.doc
            .param_drag(NodeId(1), "value", ParamValue::Number(7.0));
        let expected = app.doc.graph.clone();

        app.create_workspace("second").unwrap();
        assert!(!app.viewport.maximized);
        assert_eq!(
            app.viewport.surface_display,
            viewport::SurfaceDisplay::Shaded
        );
        let second_id = app.catalog.active_id.clone();
        app.switch_workspace(&first_id).unwrap();
        assert!(app.viewport.maximized);
        assert_eq!(
            app.viewport.surface_display,
            viewport::SurfaceDisplay::Wireframe
        );
        assert_eq!(app.doc.graph, expected);
        assert!(!app.doc.gesture_active());

        app.doc.begin_move([NodeId(1)]);
        app.doc.move_live(NodeId(1), (17.0, 9.0));
        let expected = app.doc.graph.clone();
        app.switch_workspace(&second_id).unwrap();
        app.switch_workspace(&first_id).unwrap();
        assert_eq!(app.doc.graph, expected);
        app.catalog.validate().unwrap();
    }

    #[test]
    fn duplicate_workspace_captures_live_edits_and_keeps_each_copy() {
        let mut app = memory_app();
        let original_id = app.catalog.active_id.clone();
        app.doc
            .param_drag(NodeId(1), "value", ParamValue::Number(7.0));
        let expected = app.doc.graph.clone();

        app.duplicate_workspace().unwrap();
        let copy_id = app.catalog.active_id.clone();
        assert_ne!(original_id, copy_id);
        assert!(!app.doc.gesture_active());
        let portable = app.snapshot(false).to_portable().unwrap();
        let mut replay = portable.chain.replay(None).unwrap();
        replay.apply_all(&portable.pending).unwrap();
        assert_eq!(replay, expected);

        app.doc
            .set_param(NodeId(1), "value", ParamValue::Number(9.0))
            .unwrap();
        app.switch_workspace(&original_id).unwrap();
        assert_eq!(app.doc.graph, expected);
        app.switch_workspace(&copy_id).unwrap();
        assert_eq!(
            app.doc.graph.nodes[&NodeId(1)].params["value"],
            ParamValue::Number(9.0)
        );
        app.catalog.validate().unwrap();
    }

    #[test]
    fn persisted_camera_is_restored_exactly() {
        let metadata = CameraMetadataV1 {
            view: viewport::CameraView::Right,
            plan: None,
            orientation: None,
            target: [2.0, -4.5, 9.25],
            distance: 31.0,
            yaw: -1.2,
            pitch: 0.42,
        };
        let mut viewport = ViewportPanel::new();
        restore_camera(&mut viewport, &metadata);
        assert_eq!(
            viewport.camera.target,
            mantis_kernel::Vec3::new(2.0, -4.5, 9.25)
        );
        assert_eq!(viewport.camera.distance, 31.0);
        assert_eq!(viewport.camera.view, viewport::CameraView::Right);
        assert_eq!(viewport.camera.yaw, -1.2);
        assert_eq!(viewport.camera.pitch, 0.42);
    }

    #[test]
    fn legacy_secret_is_cleared_only_after_catalog_migration() {
        assert_eq!(
            legacy_secret_for_save(true, true, false, false, "secret"),
            ""
        );
        assert_eq!(
            legacy_secret_for_save(false, true, false, false, "secret"),
            "secret"
        );
        assert_eq!(
            legacy_secret_for_save(true, false, false, false, "secret"),
            "secret"
        );
        assert_eq!(
            legacy_secret_for_save(true, true, true, false, "secret"),
            "secret"
        );
        assert_eq!(
            legacy_secret_for_save(true, true, false, true, "secret"),
            "secret"
        );
    }

    #[test]
    fn backup_confirmation_only_applies_to_generated_current_key() {
        let mut dialog = KeyBackupDialog {
            payload: "encrypted".into(),
            generated_for: Some("current".into()),
            ..Default::default()
        };
        assert!(generated_backup_matches(&dialog, "current"));
        assert!(!generated_backup_matches(&dialog, "different"));
        dialog.generated_for = None;
        assert!(!generated_backup_matches(&dialog, "current"));
    }

    #[test]
    fn remote_check_identity_is_project_bound_before_state_is_accepted() {
        let chain = mantis_chain::Chain::new_scoped(&"ab".repeat(32)).unwrap();
        let info = RemoteInfo {
            api_version: 2,
            chain_format_version: chain.format_version().unwrap(),
            project_id: "different-project".into(),
            chain_id: chain.chain_id().unwrap().map(str::to_owned),
            genesis_hash: chain.blocks[0].hash.clone(),
            len: chain.len(),
            head: chain.head().hash.clone(),
            access: AccessState::Owner,
        };

        let error = MantisApp::validate_remote_identity(&chain, true, "requested-project", &info)
            .unwrap_err();
        assert!(error.contains("different-project"), "{error}");
        assert!(error.contains("requested-project"), "{error}");
    }
}
