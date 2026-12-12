using System.Text;
using static MantisCAD.Review.ReviewHost;

namespace MantisCAD.Review;

public static class ReviewText
{
    private static string Number(double? n) => n?.ToString("#,##0.###") ?? "—";
    private static string Dimensions(Bounds? box) => box is null ? "—" :
        string.Join(" × ", box.Max.Zip(box.Min, (max, min) => Number(max - min)));

    public static string Describe(Comparison review)
    {
        var a = review.Before;
        var b = review.After;
        var text = new StringBuilder($"A #{a.Index} → B #{b.Index}\n");
        void Pair(string label, double? x, double? y) =>
            text.AppendLine($"{label}   {Number(x)} → {Number(y)}");
        foreach (var name in a.Variables.Keys.Union(b.Variables.Keys))
            Pair(name, a.Variables.TryGetValue(name, out var x) ? x : null,
                b.Variables.TryGetValue(name, out var y) ? y : null);
        Pair(T("Objects", "객체"), a.Summary.ObjectCount, b.Summary.ObjectCount);
        Pair(T("Curve length (mm)", "곡선 길이 (mm)"), a.Summary.CurveLength, b.Summary.CurveLength);
        Pair(T("Mesh area (mm²)", "메시 면적 (mm²)"), a.Summary.MeshSurfaceArea, b.Summary.MeshSurfaceArea);
        text.AppendLine($"A  {Dimensions(a.Summary.Bounds)} mm");
        text.AppendLine($"B  {Dimensions(b.Summary.Bounds)} mm");
        foreach (var snap in new[] { a, b }.DistinctBy(s => s.Index))
        {
            var r = review.Revisions.First(r => r.Index == snap.Index);
            text.AppendLine().AppendLine($"#{r.Index} · {snap.Source} · {r.Author}");
            if (r.TimestampMs is >= 0 and <= 253402300799999)
                text.AppendLine(DateTimeOffset.FromUnixTimeMilliseconds(r.TimestampMs).ToLocalTime().ToString("g"));
            text.AppendLine(r.Message);
            text.AppendLine(T("Public key", "공개 키")).AppendLine(r.PublicKey);
            text.AppendLine(T("Revision hash", "리비전 해시")).AppendLine(r.Hash);
        }
        return text.ToString();
    }
}
