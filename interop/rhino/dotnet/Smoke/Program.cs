// Exercise the actual .NET -> Rust -> .NET protocol without loading RhinoCommon.
// Run against the two signed sample workspaces. Never initialize an identity.
using System.Globalization;
using MantisCAD.Review;

if (args.Length != 2) throw new ArgumentException("Usage: Smoke <path to mantis-review> <sample directory>");
static void Assert(bool ok, string what)
{
    if (!ok) throw new InvalidDataException(what);
}
static async Task Reject<T>(Func<Task> call) where T : Exception
{
    try { await call(); }
    catch (T) { return; }
    throw new InvalidOperationException($"Expected {typeof(T)}.");
}

var bridge = new Bridge(Path.GetFullPath(args[0]));
var sample = Path.GetFullPath(args[1]);
var lampFile = Path.Combine(sample, "lamp.mantis");
var facadeFile = Path.Combine(sample, "facade.mantis");
var lamp = await bridge.Review(lampFile);
var facade = await bridge.Review(facadeFile, 1, 2);
Assert(lamp.After.Source == "rhino" && lamp.Head == lamp.Revisions[^1].Hash, "Lamp origin or head");
Assert(lamp.Before.Variables["Height (mm)"] == 240 && lamp.After.Variables["Height (mm)"] == 320, "Lamp heights");
Assert(lamp.After.Objects.Sum(o => o.Triangles?.Length) > 0, "Lamp triangles");
Assert(facade.Before.Objects.Length == 12 && facade.After.Objects.Length == 15, "Facade object counts");
Assert(facade.After.Source == "grasshopper" && facade.After.Summary.CurveLength == 210_000, "Facade geometry");
Assert(facade.After.Summary.Bounds?.Max[0] == 18_000, "Facade units");
var reversed = await bridge.Review(facadeFile, 2, 1);
Assert(reversed.Before.Variables["Bays"] == 9 && reversed.After.Variables["Bays"] == 6, "Revision order");
var single = await bridge.Review(facadeFile, 1, 1);
Assert(single.Before.Index == 1 && single.After.Index == 1, "Same revision");
var capture = new Capture("grasshopper", [], facade.After.Objects.Reverse().ToArray());
Assert(capture.HasSameScope(facade.After) && !capture.HasSameScope(facade.Before), "Object scope");
Assert(Capture.PairVariables(["베이", "Length"], [9, 2_000])["베이"] == 9, "Variable order");
await Reject<ArgumentException>(() => Task.FromResult(Capture.PairVariables(["a", " a "], [1, 2])));
await Reject<ArgumentException>(() => Task.FromResult(Capture.PairVariables(["b"], [])));
await Reject<ArgumentException>(() => Task.FromResult(Capture.PairVariables(["c"], [double.PositiveInfinity])));
CultureInfo.CurrentCulture = CultureInfo.InvariantCulture;
Assert(ReviewText.Describe(lamp).Contains("240 → 320"), "Review summary");
CultureInfo.CurrentUICulture = new CultureInfo("ko-KR");
Assert(ReviewText.Describe(lamp).Contains("공개 키"), "Korean summary");
await Reject<InvalidOperationException>(() => bridge.Review(lampFile, 0, 2));
var temp = Directory.CreateTempSubdirectory("mantis-review-");
try
{
    var copy = Path.Combine(temp.FullName, "조명 사본.mantis");
    await Reject<IOException>(() => bridge.CopyReview(lampFile, facade.Head, copy));
    Assert(!File.Exists(copy), "Stale copy created");
    await bridge.CopyReview(lampFile, lamp.Head, copy);
    Assert(File.ReadAllBytes(copy).SequenceEqual(File.ReadAllBytes(lampFile)), "Copy differs");
    await Reject<IOException>(() => bridge.CopyReview(facadeFile, facade.Head, copy));
    Assert((await bridge.Review(copy)).Head == lamp.Head, "Copy overwritten");
    var bytes = File.ReadAllBytes(copy);
    int hashOffset = bytes.AsSpan().IndexOf(System.Text.Encoding.UTF8.GetBytes(lamp.Head));
    Assert(hashOffset >= 0, "Missing revision hash");
    bytes[hashOffset] = bytes[hashOffset] == 'a' ? (byte)'b' : (byte)'a';
    await File.WriteAllBytesAsync(copy, bytes);
    await Reject<InvalidOperationException>(() => bridge.Review(copy));
    if (!OperatingSystem.IsWindows())
    {
        // Linux has no Windows signing identity. Getting this specific error
        // proves the real save request (including every geometry field) parsed.
        var key = await bridge.Identity();
        Assert(key.PublicKey.Length == 0 && key.Name.Length == 0, "Linux identity");
        try { await bridge.Save(copy, null, "capture", capture); throw new Exception("Unsigned save"); }
        catch (InvalidOperationException ex) when (ex.Message.Contains("signing identity")) { }
    }
}
finally { temp.Delete(true); }
Console.WriteLine("PASS: sample review, A/B, capture scope, variables, localization, copy, stale head and tamper detection.");
