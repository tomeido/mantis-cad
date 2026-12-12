using System.Diagnostics;
using System.Text;
using System.Text.Json;
using static MantisCAD.Review.ReviewHost;

namespace MantisCAD.Review;

/// <summary>One short-lived, local helper per request. Keep passwords and model
/// content off the process command line. No PATH lookup or shell expansion.</summary>
public sealed class Bridge(string executable)
{
    private static readonly JsonSerializerOptions Json = new() { PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower };
    public Task<Identity> Identity() => Send<Identity>(new { op = "identity" });
    public Task<Identity> Init(string name) => Send<Identity>(new { op = "init", name });
    public Task<Identity> Backup(string path, string password) => Send<Identity>(new { op = "backup", path, password });
    public Task<Identity> Restore(string path, string password) => Send<Identity>(new { op = "restore", path, password });
    public Task<Comparison> Save(string path, string? expectedHead, string message, Capture capture) =>
        Send<Comparison>(new { op = "save", path, expected_head = expectedHead, message, capture });
    public Task<Comparison> Review(string path, int? from = null, int? to = null) =>
        Send<Comparison>(new { op = "review", path, from, to });

    // Hold the original open without write/delete sharing through the copy.
    // A concurrent editor may have appended a revision since the panel opened.
    public async Task<string> CopyReview(string path, string expectedHead, string destination)
    {
        using var source = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read);
        if ((await Review(path)).Head != expectedHead)
            throw new IOException(T("The file changed. Reopen it before sharing.", "파일이 바뀌었습니다. 다시 열고 공유하세요."));
        using var output = new FileStream(destination, FileMode.CreateNew, FileAccess.Write, FileShare.None);
        try
        {
            await source.CopyToAsync(output);
            output.Flush(flushToDisk: true);
        }
        catch
        {
            output.Dispose();
            File.Delete(destination);
            throw;
        }
        return destination;
    }

    private async Task<TResult> Send<TResult>(object request)
    {
        if (!Path.IsPathFullyQualified(executable) || !File.Exists(executable))
            throw new FileNotFoundException(T("Missing tools/mantis-review.exe. Reinstall MantisCAD Review.",
                "tools/mantis-review.exe가 없습니다. MantisCAD Review를 다시 설치하세요."));
        var start = new ProcessStartInfo(executable)
        {
            UseShellExecute = false, CreateNoWindow = true,
            RedirectStandardInput = true, RedirectStandardOutput = true, RedirectStandardError = true,
            StandardErrorEncoding = Encoding.UTF8,
            WorkingDirectory = Path.GetDirectoryName(executable)!
        };
        using var process = Process.Start(start) ?? throw new IOException(
            T("Could not launch MantisCAD Review.", "MantisCAD Review를 시작할 수 없습니다."));
        using var timer = new CancellationTokenSource(TimeSpan.FromSeconds(90));
        using var registration = timer.Token.Register(() => Stop(process));
        try
        {
            var error = process.StandardError.ReadToEndAsync();
            var output = new MemoryStream();
            var read = process.StandardOutput.BaseStream.CopyToAsync(output);
            try
            {
                await using var input = process.StandardInput.BaseStream;
                await JsonSerializer.SerializeAsync(input, request, Json, timer.Token);
            }
            catch (IOException) when (process.HasExited)
            {
                // The helper can reject a large request before reading it in full.
            }
            await process.WaitForExitAsync(timer.Token);
            await read;
            if (process.ExitCode != 0) throw new InvalidOperationException((await error).Trim());
            return JsonSerializer.Deserialize<TResult>(output.GetBuffer().AsSpan(0, (int)output.Length), Json)
                ?? throw new InvalidDataException(T("Empty review response.", "검토 결과를 받지 못했습니다."));
        }
        catch (Exception) when (timer.IsCancellationRequested)
        {
            throw new TimeoutException(T("Timed out. Reopen the file to check whether a revision was saved.",
                "작업 시간이 초과되었습니다. 파일을 다시 열어 저장 여부를 확인하세요."));
        }
        finally { Stop(process); }
    }

    private static void Stop(Process process)
    {
        try { if (!process.HasExited) process.Kill(); }
        catch (InvalidOperationException) { } // Already exited.
    }
}
