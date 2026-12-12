using System.Runtime.InteropServices;
using Rhino;
using Rhino.Commands;
using Rhino.PlugIns;
using Rhino.UI;
using static MantisCAD.Review.ReviewHost;

[assembly: Guid(PluginId)]
[assembly: PlugInDescription(DescriptionType.Organization, "MantisCAD")]
[assembly: PlugInDescription(DescriptionType.WebSite, "https://github.com/tomeido/mantis-cad")]
[assembly: PlugInDescription(DescriptionType.Icon, "MantisCAD.ico")]

namespace MantisCAD.Host;

public sealed class ReviewPlugin : PlugIn
{
    internal static readonly string Home = Path.GetDirectoryName(typeof(ReviewPlugin).Assembly.Location)!;
    private System.Drawing.Icon? icon;

    protected override LoadReturnCode OnLoad(ref string errorMessage)
    {
        using var stream = typeof(ReviewPlugin).Assembly.GetManifestResourceStream("MantisCAD.ico")!;
        icon = new System.Drawing.Icon(stream, 32, 32);
        Panels.RegisterPanel(this, typeof(ReviewPanel), "MantisCAD Review", icon, PanelType.PerDoc);
        return LoadReturnCode.Success;
    }

    protected override void OnShutdown() => icon?.Dispose();
}

public sealed class ReviewCommand : Command
{
    public override string EnglishName => "MantisCADReview";

    protected override Result RunCommand(RhinoDoc doc, RunMode mode)
    {
        Panels.OpenPanel(typeof(ReviewPanel), true);
        return Result.Success;
    }
}
