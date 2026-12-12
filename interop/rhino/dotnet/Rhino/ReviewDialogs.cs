using Eto.Drawing;
using Eto.Forms;
using MantisCAD.Review;
using Rhino.UI;
using System.Globalization;
using static MantisCAD.Review.ReviewHost;

namespace MantisCAD.Host;

internal static class ReviewDialogs
{
    internal const string Title = "MantisCAD Review";
    private const string KeySuffix = ".mantis-key";

    public static string? FilePath(Control owner, bool save, bool key = false)
    {
        var suffix = key ? KeySuffix : ".mantis";
        using FileDialog dialog = save ? new Eto.Forms.SaveFileDialog() : new Eto.Forms.OpenFileDialog();
        dialog.Filters.Add(new FileFilter(key ? "MantisCAD signing key" : Title, suffix));
        if (dialog.ShowDialog(owner) != DialogResult.Ok) return null;
        string path = dialog.FileName;
        if (!path.EndsWith(suffix, StringComparison.OrdinalIgnoreCase))
        {
            if (!save) throw new IOException(T($"Open a {suffix} file.", $"{suffix} 파일을 선택하세요."));
            path += suffix;
        }
        if (save && File.Exists(path)) throw new IOException(T("Choose a new file name.", "새 파일 이름을 선택하세요."));
        return path;
    }

    private static Label Info(string text) => new() { Text = text, Wrap = WrapMode.Word, Width = 365 };

    private static bool Show(Control owner, string action, Action accept, params Control[] fields)
    {
        var ok = new Button { Text = action };
        var cancel = new Button { Text = T("Cancel", "취소") };
        var form = new DynamicLayout { Padding = 16, DefaultSpacing = new Size(8, 8) };
        foreach (var field in fields) form.Add(field, true);
        form.AddSeparateRow(null, cancel, ok);
        using var dialog = new Dialog<bool> { Title = Title, Content = form, DefaultButton = ok, AbortButton = cancel };
        ok.Click += (_, _) =>
        {
            try { accept(); dialog.Close(true); }
            catch (ArgumentException error) { MessageBox.Show(dialog, error.Message, Title, MessageBoxType.Warning); }
        };
        cancel.Click += (_, _) => dialog.Close(false);
        dialog.UseRhinoStyle();
        return dialog.ShowModal(owner);
    }

    internal static bool Confirm(Control owner, string message) =>
        MessageBox.Show(owner, message, Title, MessageBoxButtons.YesNo, MessageBoxType.Warning,
            MessageBoxDefaultButton.No) == DialogResult.Yes;

    public static void SigningKey(Control owner, Bridge bridge, Identity key, Action<Func<Task<Identity>>> run)
    {
        bool existing = key.PublicKey.Length > 0;
        if (!existing)
        {
            var name = new TextBox { MaxLength = 80, PlaceholderText = T("Your name", "작성자 이름") };
            var restore = new CheckBox { Text = T("Restore from .mantis-key instead", "기존 .mantis-key에서 복원") };
            restore.CheckedChanged += (_, _) => name.Enabled = restore.Checked != true;
            string? author = null;
            void Accept()
            {
                author = restore.Checked == true ? null : name.Text.Trim();
                if (author == "") throw new ArgumentException(T("Enter a name.", "작성자 이름을 입력하세요."));
            }
            if (!Show(owner, T("Continue", "계속"), Accept,
                Info(T("Set up your local signing key. Your name and public key will appear on every revision.",
                    "로컬 서명 키를 설정하세요. 저장한 리비전마다 이름과 공개 키가 표시됩니다.")), name, restore)) return;
            if (author != null)
            {
                run(() => bridge.Init(author));
                return;
            }
        }
        var path = FilePath(owner, save: existing, key: true);
        if (path == null) return;
        var password = new PasswordBox();
        var confirmation = new PasswordBox();
        var fields = new List<Control>();
        if (existing)
        {
            fields.Add(Info(T("Back up the local key separately. Never send a signing key with a review.",
                "서명 키는 별도로 보관하세요. 검토 파일과 함께 보내지 마세요.")));
        }
        fields.Add(Info(T("Password (at least 8 characters)", "비밀번호 (8자 이상)")));
        fields.Add(password);
        if (existing)
        {
            fields.Add(Info(T("Repeat password", "비밀번호 확인")));
            fields.Add(confirmation);
        }
        string secret = "";
        void CheckPassword()
        {
            secret = password.Text;
            if (secret.EnumerateRunes().Count() < 8 || (existing && secret != confirmation.Text))
                throw new ArgumentException(T("Check the password length and confirmation.", "비밀번호 길이와 확인 입력을 확인하세요."));
        }
        if (!Show(owner, existing ? T("Encrypt backup", "암호화 백업") : T("Restore key", "키 복원"),
            CheckPassword, fields.ToArray())) return;
        run(() => existing ? bridge.Backup(path, secret) : bridge.Restore(path, secret));
    }

    public static (string Path, string Message, string? ExpectedHead)? Save(
        Control owner, Capture capture, Identity key, string? currentPath, Comparison? review, Preview? latest)
    {
        var objects = capture.Objects;
        var triangles = objects.Sum(o => (long)(o.Triangles?.Length ?? 0));
        string counts = T($"{objects.Length:N0} objects · {triangles:N0} triangles · {capture.Variables.Count} variables",
            $"객체 {objects.Length:N0}개 · 삼각형 {triangles:N0}개 · 변수 {capture.Variables.Count}개");
        var fields = new List<Control>
        {
            Info($"{key.Name} · {key.PublicKey[..12]}…\n{capture.Source} · mm\n{counts}"),
            Info(T("Curves become polylines and surfaces become meshes. Only the captured results and named numbers are included.",
                "곡선은 폴리라인, 곡면은 메시로 저장합니다. 캡처한 결과와 지정한 변수만 포함합니다."))
        };
        bool canAppend = currentPath != null && review != null && latest != null &&
            !currentPath.StartsWith(ReviewPlugin.Home + Path.DirectorySeparatorChar, StringComparison.OrdinalIgnoreCase);
        var choice = new DropDown();
        if (canAppend)
        {
            choice.Items.Add(T($"Add revision · {Path.GetFileName(currentPath)}", $"리비전 추가 · {Path.GetFileName(currentPath)}"));
            choice.Items.Add(T("New review", "새 검토 파일"));
            choice.SelectedIndex = 0;
            fields.Add(choice);
        }
        else fields.Add(Info(T("New review", "새 검토 파일")));
        var variable = new TextBox { PlaceholderText = "Height (mm)", MaxLength = 120 };
        var value = new TextBox { PlaceholderText = "240" };
        if (capture.Source == "rhino")
        {
            fields.Add(Info(T("Optional variable name and value", "변수 이름과 값 (선택)")));
            fields.Add(variable);
            fields.Add(value);
        }
        var note = new TextBox { MaxLength = 500, PlaceholderText = T("What changed?", "어떤 점이 바뀌었나요?") };
        fields.Add(note);
        bool append = false;
        string message = "";
        void AcceptCapture()
        {
            append = canAppend && choice.SelectedIndex == 0;
            message = note.Text.Trim();
            if (message.Length == 0) throw new ArgumentException(T("Enter a revision note.", "리비전 설명을 입력하세요."));
            if (capture.Source == "rhino" && (variable.Text.Trim() != "" || value.Text.Trim() != ""))
            {
                if (!double.TryParse(value.Text, NumberStyles.Float, CultureInfo.CurrentCulture, out double number) &&
                    !double.TryParse(value.Text, NumberStyles.Float, CultureInfo.InvariantCulture, out number))
                    throw new ArgumentException(T("Enter a numeric variable value.", "변수에 숫자를 입력하세요."));
                foreach (var pair in Capture.PairVariables([variable.Text], [number]))
                    capture.Variables[pair.Key] = pair.Value;
            }
        }
        if (!Show(owner, T("Sign and save…", "서명 후 저장…"), AcceptCapture, fields.ToArray())) return null;
        if (append)
        {
            if (!capture.HasSameScope(latest!) && !Confirm(owner, T(
                "The object IDs or source changed. This selection becomes the complete next revision. Missing objects will only remain in earlier revisions. Continue?",
                "객체 ID 또는 출처가 달라졌습니다. 새 리비전에는 현재 선택한 객체만 포함되며 빠진 객체는 이전 기록에 남습니다. 계속할까요?"))) return null;
            return (currentPath!, message, review!.Head);
        }
        string? path = FilePath(owner, save: true);
        return path == null ? null : (path, message, null);
    }
}
