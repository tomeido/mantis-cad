using Grasshopper.Kernel;
using Grasshopper.Kernel.Data;
using Grasshopper.Kernel.Types;
using MantisCAD.Review;
using Rhino;
using Rhino.PlugIns;
using Rhino.UI;
using static MantisCAD.Review.ReviewHost;

[assembly: System.Runtime.InteropServices.Guid(MantisCAD.Grasshopper.CaptureLibrary.LibraryId)]

namespace MantisCAD.Grasshopper;

public sealed class CaptureLibrary : GH_AssemblyInfo
{
    // Yak without Rhino installed derives a fallback GUID from the assembly
    // name. Match new Guid(SHA256(UTF8("MantisCADCapture"))[..16]) so package
    // restore finds the same library when inspecting the GHA inside Rhino.
    internal const string LibraryId = "5f96213c-61fd-1d5d-e265-b19bf992d858";
    public override Guid Id => new(LibraryId);
    public override string Name => "MantisCAD-Review";
    public override string AuthorName => "MantisCAD";
    public override string AuthorContact => "https://github.com/tomeido/mantis-cad";
    public override string Description => T("Send evaluated results to MantisCAD Review.", "계산한 결과를 MantisCAD Review로 전달합니다.");
    public override Bitmap Icon => Logo.Value;

    internal static readonly Lazy<Bitmap> Logo = new(() =>
    {
        using var stream = typeof(CaptureLibrary).Assembly.GetManifestResourceStream("MantisCAD.png")!;
        using var image = new Bitmap(stream);
        return new Bitmap(image, 24, 24);
    });
}

public sealed class CaptureComponent : GH_Component
{
    private GH_Structure<IGH_GeometricGoo>? geometry;
    private Dictionary<string, double>? variables;
    private uint documentSerial;
    private UnitSystem units;

    public CaptureComponent() : base("MantisCAD Capture", "Capture",
        T("Right-click to save this solution in MantisCAD Review. Recomputing never saves.",
          "우클릭으로 현재 결과를 저장합니다. 다시 계산할 때는 저장하지 않습니다."),
        "MantisCAD", "Review") { }

    public override Guid ComponentGuid => new("16bf8111-8bd2-4d6a-a177-04bd95f612cf");
    protected override Bitmap Icon => CaptureLibrary.Logo.Value;

    protected override void RegisterInputParams(GH_InputParamManager p)
    {
        p.AddGeometryParameter("Geometry", "G", T("Final points, curves, meshes or Breps.", "최종 점, 곡선, 메시 또는 Brep."), GH_ParamAccess.tree);
        // Tree access keeps a single SolveInstance per solution. Pair N and V
        // in branch/item order without flattening the geometry or replaying GH.
        p.AddTextParameter("Names", "N", T("Optional variable names in Values order.", "선택 사항. Values 순서대로 변수 이름을 연결하세요."), GH_ParamAccess.tree);
        p.AddNumberParameter("Values", "V", T("One numeric value per name.", "각 변수 이름에 해당하는 숫자."), GH_ParamAccess.tree);
        p[1].Optional = true;
        p[2].Optional = true;
    }

    protected override void RegisterOutputParams(GH_OutputParamManager p) =>
        p.AddIntegerParameter("Count", "C", T("Number of input objects.", "입력 객체 수."), GH_ParamAccess.item);

    public override void ClearData()
    {
        geometry = null;
        variables = null;
        base.ClearData();
    }

    protected override void SolveInstance(IGH_DataAccess data)
    {
        geometry = null;
        variables = null;
        Message = "";
        if (!data.GetDataTree(0, out GH_Structure<IGH_GeometricGoo> shapes)) return;
        if (shapes.DataCount is 0 or > 10_000)
        {
            AddRuntimeMessage(GH_RuntimeMessageLevel.Error, T("Supply 1–10,000 objects.", "객체 1~10,000개를 연결하세요."));
            return;
        }
        data.GetDataTree(1, out GH_Structure<GH_String> names);
        data.GetDataTree(2, out GH_Structure<GH_Number> values);
        try
        {
            variables = Capture.PairVariables(
                names?.Branches.SelectMany(b => b).Take(101).Select(s => s?.Value ?? "").ToArray() ?? [],
                values?.Branches.SelectMany(b => b).Take(101).Select(v => v?.Value ?? double.NaN).ToArray() ?? []);
        }
        catch (ArgumentException error)
        {
            AddRuntimeMessage(GH_RuntimeMessageLevel.Error, error.Message);
            return;
        }
        var doc = RhinoDoc.ActiveDoc;
        if (doc is null) return;
        units = doc.ModelUnitSystem;
        documentSerial = doc.RuntimeSerialNumber;
        geometry = shapes;
        data.SetData(0, shapes.DataCount);
        Message = T("Right-click to capture", "우클릭하여 캡처");
    }

    protected override void AppendAdditionalComponentMenuItems(ToolStripDropDown menu)
    {
        base.AppendAdditionalComponentMenuItems(menu);
        Menu_AppendSeparator(menu);
        Menu_AppendItem(menu, T("Capture in MantisCAD…", "MantisCAD에서 캡처…"), CaptureNow, Ready);
    }

    private bool Ready => !Locked && Phase == GH_SolutionPhase.Computed && geometry != null && variables != null;

    private void CaptureNow(object? sender, EventArgs args)
    {
        try
        {
            var doc = RhinoDoc.ActiveDoc;
            if (!Ready || doc is null || doc.RuntimeSerialNumber != documentSerial || doc.ModelUnitSystem != units)
                throw new InvalidOperationException(T("Recompute in the current Rhino document first.", "현재 Rhino 문서에서 먼저 다시 계산하세요."));
            var builder = new CaptureBuilder(doc);
            var tree = geometry!;
            for (int b = 0; b < tree.PathCount; b++)
            {
                string path = string.Join(";", tree.Paths[b].Indices);
                var branch = tree.Branches[b];
                for (int i = 0; i < branch.Count; i++)
                {
                    string id = $"{InstanceGuid:D}:{{{path}}}:{i}";
                    var shape = branch[i];
                    if (shape == null || !shape.IsValid || (shape.IsReferencedGeometry && !shape.IsGeometryLoaded))
                        throw new InvalidDataException(T("Missing or invalid geometry at ", "형상이 없거나 유효하지 않습니다. ") + id);
                    builder.Add(id, shape.ScriptVariable());
                }
            }
            var capture = builder.Finish("grasshopper", variables!);
            Guid pluginId = new(PluginId);
            if (PlugIn.Find(pluginId) == null && !PlugIn.LoadPlugIn(pluginId))
                throw new InvalidOperationException(T("Install MantisCAD Review in Rhino first.", "Rhino에 MantisCAD Review를 먼저 설치하세요."));
            Guid panelId = new(PanelId);
            Panels.OpenPanel(panelId, true);
            if (Panels.GetPanel(panelId, doc) is not IReviewPanel panel)
                throw new InvalidOperationException(T("Run MantisCADReview in Rhino, then try again.", "Rhino에서 MantisCADReview를 실행한 뒤 다시 시도하세요."));
            panel.RequestSave(capture);
        }
        catch (Exception error)
        {
            MessageBox.Show(error.Message, "MantisCAD Capture", MessageBoxButtons.OK, MessageBoxIcon.Warning);
        }
    }
}
