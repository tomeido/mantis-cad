using System.Globalization;
using System.Text.Json.Serialization;

namespace MantisCAD.Review;

public static class ReviewHost
{
    public const string PluginId = "17cb48b4-b936-4673-8573-990497945e8c";
    public const string PanelId = "97baac76-3f9d-4054-82bd-b42aa5b9f226";
    public const string Web = "https://domeido.asuscomm.com/mantis/#review";
    public static string T(string english, string korean) =>
        CultureInfo.CurrentUICulture.TwoLetterISOLanguageName == "ko" ? korean : english;
}

// Both host assemblies use this interface. The Grasshopper solution never writes a
// file or launches another program. Only a user action calls RequestSave.
public interface IReviewPanel
{
    void RequestSave(Capture capture);
}

public record Identity(string Name, string PublicKey);

public record Item(string Id, string Kind, double[][] Points,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] int[][]? Triangles = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingDefault)] bool Closed = false);

public record Capture(string Source, Dictionary<string, double> Variables, Item[] Objects)
{
    public bool HasSameScope(Preview previous) =>
        Source == previous.Source && Objects.Length == previous.Objects.Length &&
        Objects.Select(o => o.Id).ToHashSet(StringComparer.Ordinal).SetEquals(previous.Objects.Select(o => o.Id));

    public static Dictionary<string, double> PairVariables(IReadOnlyList<string> names, IReadOnlyList<double> values)
    {
        if (names.Count != values.Count || names.Count > 100)
            throw new ArgumentException(ReviewHost.T(
                "Connect matching Names and Values lists with up to 100 entries each.",
                "Names와 Values의 항목 수를 같게 맞춰 주세요. 최대 100쌍입니다."));
        var result = new Dictionary<string, double>(StringComparer.Ordinal);
        for (var i = 0; i < names.Count; i++)
        {
            string key = names[i].Trim();
            if (key.Length is 0 or > 120 || key.Any(char.IsControl) ||
                !double.IsFinite(values[i]) || !result.TryAdd(key, values[i]))
                throw new ArgumentException(ReviewHost.T(
                    "Use unique, non-empty names (up to 120 characters) and finite numbers.",
                    "변수 이름은 중복 없이 1~120자로 쓰고, 유한한 숫자를 입력하세요."));
        }
        return result;
    }
}

public record Revision(int Index, string Author, string PublicKey, long TimestampMs, string Message, string Hash);
public record Bounds(double[] Min, double[] Max);
public record Summary(int ObjectCount, double? CurveLength, double? MeshSurfaceArea, Bounds? Bounds);
public record Preview(int Index, string Source, Dictionary<string, double> Variables, Item[] Objects, Summary Summary);
public record Comparison(string Head, Revision[] Revisions, Preview Before, Preview After);
