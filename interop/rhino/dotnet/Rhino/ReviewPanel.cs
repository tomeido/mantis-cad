using System.Diagnostics;
using System.Runtime.InteropServices;
using Eto.Drawing;
using Eto.Forms;
using MantisCAD.Review;
using Rhino;
using Rhino.UI;
using static MantisCAD.Host.ReviewDialogs;
using static MantisCAD.Review.ReviewHost;

namespace MantisCAD.Host;

[Guid(PanelId)]
public sealed class ReviewPanel : Panel, IPanel, IReviewPanel
{
    private readonly uint serial;
    private readonly Bridge bridge = new(Path.Combine(ReviewPlugin.Home, "tools", "mantis-review.exe"));
    private readonly string samples = Path.Combine(ReviewPlugin.Home, "samples");
    private readonly Label status = new() { Wrap = WrapMode.Word };
    private readonly Label file = new() { Wrap = WrapMode.Character };
    private readonly DropDown a = new(), b = new(), mode = new();
    private readonly TextArea details = new() { ReadOnly = true, Wrap = true, Height = 190 };
    private readonly DynamicLayout compare = Layout();
    private Comparison? review;
    private Preview? latest;
    private ReviewOverlay? overlay;
    private string? path;
    private bool visible, busy;

    private RhinoDoc Document => RhinoDoc.FromRuntimeSerialNumber(serial) ??
        throw new InvalidOperationException(T("The document was closed.", "문서가 닫혔습니다."));
    private Window Owner => RhinoEtoApp.MainWindowForDocument(Document);
    private static DynamicLayout Layout() => new() { DefaultSpacing = new Size(6, 6) };

    public ReviewPanel(uint documentSerialNumber)
    {
        serial = documentSerialNumber;
        var layout = Layout();
        layout.Padding = 12;
        layout.AddSeparateRow(
            Button(T("Save selection…", "선택 저장…"), () => RequestSave(CaptureBuilder.Selection(Document))),
            Button(T("Open review…", "검토 열기…"), () =>
            {
                if (FilePath(Owner, false) is { } next) Open(next);
            }));
        status.Text = T("Select geometry in Rhino or right-click MantisCAD Capture in Grasshopper.",
            "Rhino에서 객체를 선택하거나 Grasshopper에서 MantisCAD Capture를 우클릭하세요.");
        layout.Add(status, true);

        mode.DataStore = new[] { T("A + B overlay", "A + B 겹치기"), T("A only", "A만"), T("B only", "B만"), T("Off", "끄기") };
        mode.SelectedIndex = 0;
        mode.SelectedIndexChanged += (_, _) => Guard(RefreshOverlay);
        compare.Add(file, true);
        compare.AddSeparateRow(new Label { Text = "A" }, a, new Label { Text = "B" }, b,
            Button(T("Compare", "비교"), () =>
            {
                if (review == null || path == null || a.SelectedIndex < 0 || b.SelectedIndex < 0) return;
                Open(path, review.Revisions[a.SelectedIndex].Index, review.Revisions[b.SelectedIndex].Index);
            }));
        compare.AddSeparateRow(mode, Button(T("Fit in view", "화면 맞춤"), Fit));
        compare.Add(new Label { Text = T("A · Orange     B · Mint     Preview in mm", "A · 주황     B · 민트     미리보기 단위 mm") });
        compare.Add(details, true, true);
        compare.AddSeparateRow(Button(T("Export copy…", "사본 내보내기…"), Export),
            Button(T("Copy invitation", "초대 문구 복사"), Invite));
        compare.Visible = false;
        layout.Add(compare, true, true);
        layout.BeginGroup(T("Examples", "예제"), padding: 8);
        layout.AddSeparateRow(Button(T("Lamp · 240 → 320", "조명 · 240 → 320"), () => Open(Path.Combine(samples, "lamp.mantis"))),
            Button(T("Facade · 6 → 9", "입면 · 6 → 9"), () => Open(Path.Combine(samples, "facade.mantis"))));
        layout.Add(Button(T("Sample files", "예제 파일"), () => Launch(samples)));
        layout.EndGroup();
        layout.AddSeparateRow(Button(T("Signing key…", "서명 키…"), ManageKey),
            Button(T("Web viewer", "웹 뷰어"), OpenViewer));
        Content = new Scrollable { Content = layout, Border = BorderType.None };
        this.UseRhinoStyle();
    }

    private Button Button(string title, Action action)
    {
        var button = new Button { Text = title };
        button.Click += (_, _) => Guard(action);
        return button;
    }

    private static void OpenViewer()
    {
        var local = Path.Combine(ReviewPlugin.Home, "MantisCAD-Review.html");
        Launch(File.Exists(local) ? local : Web);
    }

    private static void Launch(string target) =>
        Process.Start(new ProcessStartInfo(target) { UseShellExecute = true })?.Dispose();

    private void Guard(Action action)
    {
        try { action(); }
        catch (Exception e)
        {
            status.Text = T("Could not complete this action.", "작업을 완료하지 못했습니다.");
            MessageBox.Show(Owner, e.Message, Title, MessageBoxType.Warning);
        }
    }

    // The Rhino API remains on the UI thread. Only detached geometry, helper
    // I/O and serialization run on the worker thread. Finish on the Eto loop.
    private void Run<TResult>(Func<Task<TResult>> work, Action<TResult> done)
    {
        if (busy) throw new InvalidOperationException(T("Wait for the current operation.", "현재 작업이 끝날 때까지 기다려 주세요."));
        busy = true;
        Enabled = false;
        status.Text = T("Working locally…", "로컬에서 처리 중…");
        Task.Run(work).ContinueWith(task => Application.Instance.AsyncInvoke(() =>
        {
            if (IsDisposed || RhinoDoc.FromRuntimeSerialNumber(serial) == null) return;
            Enabled = true;
            busy = false;
            status.Text = T("Ready", "준비됨");
            Guard(() => done(task.GetAwaiter().GetResult()));
        }), TaskScheduler.Default);
    }

    public void RequestSave(Capture capture)
    {
        Run(bridge.Identity, key =>
        {
            if (key.PublicKey.Length == 0)
                SigningKey(Owner, bridge, key, work => Run(work, created => SaveCapture(capture, created)));
            else SaveCapture(capture, key);
        });
    }

    private void SaveCapture(Capture capture, Identity key)
    {
        if (Save(Owner, capture, key, path, review, latest) is not { } save) return;
        Run(() => bridge.Save(save.Path, save.ExpectedHead, save.Message, capture),
            result => Display(save.Path, result, true));
    }

    private void ManageKey()
    {
        Run(bridge.Identity, key =>
        {
            if (key.PublicKey.Length > 0 && !Confirm(Owner,
                $"{key.Name}\n{key.PublicKey}\n\n" + T("Create an encrypted backup?", "암호화한 백업을 만드시겠어요?"))) return;
            SigningKey(Owner, bridge, key, work => Run(work, result =>
                status.Text = result.Name + " · " + (key.PublicKey.Length == 0
                    ? T("Signing key ready", "서명 키 준비됨") : T("Encrypted backup saved", "암호화 백업 저장됨"))));
        });
    }

    private void Open(string next, int? from = null, int? to = null)
    {
        bool selecting = from.HasValue;
        Run(() => bridge.Review(next, from, to), result =>
        {
            if (selecting && result.Head != review?.Head)
                throw new IOException(T("The review changed. Reopen the file.", "검토 파일이 바뀌었습니다. 다시 열어 주세요."));
            Display(next, result, !selecting);
        });
    }

    private void Display(string next, Comparison result, bool latestSelected)
    {
        var nextOverlay = new ReviewOverlay(Document, result);
        overlay?.Dispose();
        overlay = nextOverlay;
        path = next;
        review = result;
        if (latestSelected) latest = result.After;
        var revisions = result.Revisions;
        var labels = revisions.Select(r => $"#{r.Index}").ToArray();
        a.DataStore = labels;
        b.DataStore = labels.ToArray();
        a.SelectedIndex = Array.FindIndex(revisions, r => r.Index == result.Before.Index);
        b.SelectedIndex = Array.FindIndex(revisions, r => r.Index == result.After.Index);
        file.Text = Path.GetFileName(next) + $" · {revisions.Length:N0} " + T("signed revisions", "개 서명 리비전");
        file.ToolTip = path;
        details.Text = ReviewText.Describe(result);
        details.ScrollToStart();
        compare.Visible = true;
        status.Text = T("Signatures verified. Check public keys to confirm authors.", "서명 검증 완료. 작성자는 공개 키로 확인하세요.");
        if (latestSelected) mode.SelectedIndex = revisions.Length == 1 ? (int)Mode.B : (int)Mode.Both;
        RefreshOverlay();
    }

    private void Export()
    {
        if (review == null || path == null || !Confirm(Owner, T(
            "This copy includes every revision, earlier geometry, names, notes and public keys. Export the entire history?",
            "사본에는 이전 형상, 이름, 설명, 공개 키 등 모든 기록이 포함됩니다. 전체 이력을 내보낼까요?"))) return;
        if (FilePath(Owner, true) is not { } destination) return;
        Run(() => bridge.CopyReview(path, review.Head, destination),
            saved => status.Text = T("Copy saved · ", "사본 저장됨 · ") + Path.GetFileName(saved));
    }

    private void Invite()
    {
        Clipboard.Instance.Text = T(
            $"Open the attached .mantis file locally in MantisCAD-Review.html from the starter kit, or use the web viewer. {Web}",
            $"스타터 키트의 MantisCAD-Review.html에서 첨부한 .mantis를 열어 두 안을 비교해 주세요. 웹 뷰어에서도 열 수 있습니다. {Web}");
        status.Text = T("Invitation copied. Attach the .mantis file separately.", "초대 문구를 복사했습니다. .mantis 파일은 별도로 첨부하세요.");
    }

    private void Fit()
    {
        if (overlay == null) return;
        if (mode.SelectedIndex == (int)Mode.Off) mode.SelectedIndex = (int)Mode.Both;
        RefreshOverlay();
        var view = Document.Views.ActiveView;
        view?.ActiveViewport.ZoomBoundingBox(overlay.Extent);
        view?.Redraw();
    }

    private void RefreshOverlay()
    {
        if (overlay == null || review == null) return;
        if (visible && !overlay.Matches(Document))
        {
            overlay.Dispose();
            overlay = new ReviewOverlay(Document, review);
        }
        overlay.Mode = (Mode)mode.SelectedIndex;
        overlay.Enabled = visible && overlay.Mode != Mode.Off;
        RhinoDoc.FromRuntimeSerialNumber(serial)?.Views.Redraw();
    }

    public void PanelShown(uint documentSerialNumber, ShowPanelReason reason)
    {
        visible = true;
        if (overlay == null && review != null)
            Guard(() => overlay = new ReviewOverlay(Document, review));
        Guard(RefreshOverlay);
    }

    public void PanelHidden(uint documentSerialNumber, ShowPanelReason reason)
    {
        visible = false;
        RefreshOverlay();
    }

    public void PanelClosing(uint documentSerialNumber, bool onCloseDocument)
    {
        visible = false;
        overlay?.Dispose();
        overlay = null;
        if (!onCloseDocument) RhinoDoc.FromRuntimeSerialNumber(serial)?.Views.Redraw();
    }

    protected override void Dispose(bool disposing)
    {
        if (disposing) overlay?.Dispose();
        base.Dispose(disposing);
    }
}
