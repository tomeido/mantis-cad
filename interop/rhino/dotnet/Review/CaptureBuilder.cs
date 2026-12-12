using Rhino;
using Rhino.Geometry;
using static MantisCAD.Review.ReviewHost;

namespace MantisCAD.Review;

/// <summary>Read only on Rhino's UI thread. Only detached, millimetre geometry
/// crosses into the helper. Never modify document or Grasshopper-owned shapes.</summary>
public sealed class CaptureBuilder(RhinoDoc doc)
{
    private readonly double scale = MillimetersPerUnit(doc);
    private readonly List<Item> items = [];
    private readonly HashSet<string> ids = new(StringComparer.Ordinal);
    // Each JSON xyz or index triple needs at least 7 bytes. Fail early on
    // impossible requests before allocating arrays for every mesh in a scene.
    private long remaining = 32L * 1024 * 1024;

    public static double MillimetersPerUnit(RhinoDoc document)
    {
        UnitSystem units = document.ModelUnitSystem;
        double factor = RhinoMath.UnitScale(units, UnitSystem.Millimeters);
        if (units is UnitSystem.None or UnitSystem.CustomUnits or UnitSystem.Unset ||
            !double.IsFinite(factor) || factor <= 0)
            throw new InvalidOperationException(T("Set standard Rhino model units before capture or display.",
                "캡처하거나 표시하려면 Rhino의 모델 단위를 표준 단위로 설정하세요."));
        return factor;
    }

    public static Capture Selection(RhinoDoc document)
    {
        var builder = new CaptureBuilder(document);
        foreach (var obj in document.Objects.GetSelectedObjects(false, false))
            builder.Add(obj.Id.ToString("D"), obj.Geometry);
        return builder.Finish("rhino", []);
    }

    public void Add(string id, object value)
    {
        if (items.Count >= 10_000 || id.Length is 0 or > 120 || !ids.Add(id))
            throw new InvalidDataException(T("Check item IDs and select at most 10,000 objects.",
                "항목 ID를 확인하고 객체는 최대 10,000개까지 선택하세요."));
        try
        {
            if (value is GeometryBase geometry && !geometry.IsValid)
                throw new InvalidDataException(T("Invalid shape.", "유효하지 않은 형상입니다."));
            items.Add(value switch
            {
                Point point => new(id, "point", [Xyz(point.Location)]),
                Point3d point => new(id, "point", [Xyz(point)]),
                Line line => new(id, "polyline", [Xyz(line.From), Xyz(line.To)]),
                Polyline path => PathItem(id, path),
                Rectangle3d rect => PathItem(id, rect.ToPolyline()),
                Arc arc => ArcItem(id, arc),
                Circle circle => ArcItem(id, new Arc(circle, 2 * Math.PI)),
                Curve curve => CurveItem(id, curve),
                Mesh mesh => MeshItem(id, mesh),
                Brep brep => BrepItem(id, brep),
                Extrusion extrusion => TemporaryBrep(id, extrusion.ToBrep()),
                Surface surface => TemporaryBrep(id, Brep.CreateFromSurface(surface)),
                Box box => TemporaryBrep(id, box.ToBrep()),
                _ => throw new NotSupportedException(T(
                    "Unsupported type. Select points, curves, meshes, surfaces, extrusions or Breps.",
                    "점·곡선·메시·곡면·돌출 또는 Brep만 선택하세요."))
            });
        }
        catch (Exception error) when (error is not OutOfMemoryException)
        {
            throw new InvalidDataException($"{id} ({value?.GetType().Name}) — {error.Message}", error);
        }
    }

    public Capture Finish(string source, Dictionary<string, double> variables)
    {
        if (items.Count == 0) throw new InvalidDataException(
            T("Select objects or connect Geometry first.", "객체를 선택하거나 Geometry를 연결하세요."));
        return new(source, variables, items.OrderBy(i => i.Id, StringComparer.Ordinal).ToArray());
    }

    private double[] Xyz(Point3d p)
    {
        if (!p.IsValid) throw BadShape();
        return [p.X * scale, p.Y * scale, p.Z * scale];
    }

    private Item ArcItem(string id, Arc arc)
    {
        using var curve = new ArcCurve(arc);
        return CurveItem(id, curve);
    }

    private Item CurveItem(string id, Curve curve)
    {
        if (curve.TryGetPolyline(out var path)) return PathItem(id, path);
        using var approximated = curve.ToPolyline(doc.ModelAbsoluteTolerance, doc.ModelAngleToleranceRadians, 0, 0);
        if (approximated is null || !approximated.TryGetPolyline(out var polyline)) throw BadShape();
        return PathItem(id, polyline);
    }

    private Item PathItem(string id, Polyline path)
    {
        if (!path.IsValid) throw BadShape();
        int count = path.Count - (path.IsClosed ? 1 : 0);
        Reserve(count, 0, 100_000);
        return new(id, "polyline", path.Take(count).Select(Xyz).ToArray(), Closed: path.IsClosed);
    }

    private Item TemporaryBrep(string id, Brep? brep)
    {
        using (brep) return BrepItem(id, brep ?? throw BadShape());
    }

    private Item BrepItem(string id, Brep brep)
    {
        Mesh[] pieces = Mesh.CreateFromBrep(brep, MeshingParameters.FastRenderMesh) ?? throw BadShape();
        using var merged = new Mesh();
        try
        {
            foreach (var piece in pieces)
            {
                if (piece is null || !piece.IsValid) throw BadShape();
                if (piece.Vertices.Count > 500_000 - merged.Vertices.Count ||
                    piece.Faces.Count > 1_000_000 - merged.Faces.Count) throw TooLarge();
                merged.Append(piece);
            }
            return MeshItem(id, merged);
        }
        finally { foreach (var piece in pieces) piece?.Dispose(); }
    }

    private Item MeshItem(string id, Mesh mesh)
    {
        int triangles = checked(mesh.Faces.Count + mesh.Faces.QuadCount);
        if (triangles == 0) throw BadShape();
        Reserve(mesh.Vertices.Count, triangles, 500_000);
        // Rhino chooses the diagonal. Convert only a private copy.
        using Mesh? converted = mesh.Faces.QuadCount > 0 ? mesh.DuplicateMesh() : null;
        converted?.Faces.ConvertQuadsToTriangles();
        Mesh result = converted ?? mesh;
        if (result.Faces.Count != triangles || result.Faces.QuadCount != 0 || !result.IsValid) throw BadShape();
        var points = new double[result.Vertices.Count][];
        for (var i = 0; i < points.Length; i++) points[i] = Xyz(result.Vertices.Point3dAt(i));
        return new(id, "mesh", points, result.Faces.Select(f => new[] { f.A, f.B, f.C }).ToArray());
    }

    private void Reserve(int vertices, int triangles, int limit)
    {
        remaining -= 7L * (vertices + (long)triangles);
        if (vertices > limit || triangles > 1_000_000 || remaining < 0) throw TooLarge();
    }

    private static InvalidDataException TooLarge() => new(T(
        "Reduce the selection or simplify geometry. Limit per mesh: 500,000 vertices and 1,000,000 triangles. Limit per curve: 100,000 points.",
        "선택 범위를 줄이거나 형상을 단순화하세요. 메시당 정점 50만 개, 삼각형 100만 개, 곡선당 점 10만 개까지 지원합니다."));
    private static InvalidDataException BadShape() => new(T("Could not create a valid preview.", "유효한 미리보기를 만들 수 없습니다."));
}
