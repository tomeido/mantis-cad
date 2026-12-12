using System.Drawing;
using MantisCAD.Review;
using Rhino;
using Rhino.Display;
using Rhino.Geometry;

namespace MantisCAD.Host;

internal enum Mode { Both, A, B, Off }

/// <summary>Private drawing buffers, never document objects. Draw calls use the
/// cached Rhino data only. No meshing, file access or graph evaluation here.</summary>
internal sealed class ReviewOverlay : DisplayConduit, IDisposable
{
    private readonly uint serial;
    private readonly UnitSystem units;
    private readonly Frame a = new(Color.FromArgb(237, 124, 42), 4);
    private readonly Frame b = new(Color.FromArgb(105, 219, 178), 2);
    public Mode Mode { get; set; }
    public BoundingBox Extent { get; }

    public ReviewOverlay(RhinoDoc doc, Comparison comparison)
    {
        serial = doc.RuntimeSerialNumber;
        units = doc.ModelUnitSystem;
        var factor = 1.0 / CaptureBuilder.MillimetersPerUnit(doc);
        var extent = BoundingBox.Empty;
        try
        {
            a.Load(comparison.Before, factor, ref extent);
            b.Load(comparison.After, factor, ref extent);
            extent.Inflate(Math.Max(doc.ModelAbsoluteTolerance * 10, extent.Diagonal.Length * 0.05));
            Extent = extent;
        }
        catch { Dispose(); throw; }
    }

    public bool Matches(RhinoDoc? doc) =>
        doc?.RuntimeSerialNumber == serial && doc.ModelUnitSystem == units;

    protected override void CalculateBoundingBox(CalculateBoundingBoxEventArgs e)
    {
        if (Matches(e.RhinoDoc)) e.IncludeBoundingBox(Extent);
    }

    protected override void DrawForeground(DrawEventArgs e)
    {
        if (!Matches(e.RhinoDoc)) return;
        if (Mode is Mode.Both or Mode.A) a.Draw(e.Display);
        if (Mode is Mode.Both or Mode.B) b.Draw(e.Display);
    }

    public void Dispose()
    {
        Enabled = false;
        a.Dispose();
        b.Dispose();
    }

    private sealed class Frame(Color color, int width) : IDisposable
    {
        private readonly List<Point3d> points = [];
        private readonly List<Point3d[]> lines = [];
        private readonly List<Mesh> meshes = [];

        public void Load(Preview snapshot, double factor, ref BoundingBox extent)
        {
            foreach (var item in snapshot.Objects)
            {
                var xyz = new Point3d[item.Points.Length + (item.Closed ? 1 : 0)];
                for (int i = 0; i < item.Points.Length; i++)
                {
                    double[] p = item.Points[i];
                    xyz[i] = new Point3d(p[0] * factor, p[1] * factor, p[2] * factor);
                    if (!xyz[i].IsValid) throw new InvalidDataException("Invalid Rhino display coordinates.");
                    extent.Union(xyz[i]);
                }
                switch (item.Kind)
                {
                    case "point":
                        points.Add(xyz[0]);
                        break;
                    case "polyline":
                        if (item.Closed) xyz[^1] = xyz[0];
                        lines.Add(xyz);
                        break;
                    case "mesh":
                        var mesh = new Mesh();
                        meshes.Add(mesh);
                        mesh.Vertices.UseDoublePrecisionVertices = true;
                        mesh.Vertices.AddVertices(xyz);
                        foreach (int[] t in item.Triangles!) mesh.Faces.AddFace(t[0], t[1], t[2]);
                        break;
                    default: throw new InvalidDataException("Unknown preview geometry.");
                }
            }
        }

        public void Draw(DisplayPipeline pipeline)
        {
            foreach (var mesh in meshes) pipeline.DrawMeshWires(mesh, color, width / 2);
            foreach (var line in lines) pipeline.DrawPolyline(line, color, width);
            foreach (var point in points) pipeline.DrawPoint(point, PointStyle.RoundDot, width + 2, color);
        }

        public void Dispose()
        {
            foreach (var mesh in meshes) mesh.Dispose();
            meshes.Clear();
        }
    }
}
