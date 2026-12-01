using System;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Net.Http;
using System.Reflection;
using System.Security.Cryptography;
using System.Text.Json;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;

namespace SnapTool;

/// <summary>A newer release found on GitHub.</summary>
internal sealed record UpdateInfo(Version Version, string Tag, string InstallerName, string InstallerUrl, string? Sha256, string PageUrl);

/// <summary>
/// Finds new SnapTool releases on GitHub and installs them. The update is just the normal installer run silently:
/// it keeps the same AppId, so it replaces the program files and leaves settings.json (in %APPDATA%), the captures
/// folder and "Start with Windows" alone.
/// </summary>
internal static class UpdateService
{
    public const string DefaultFeed = "https://api.github.com/repos/NishantKhatri1983/SnapTool/releases/latest";
    const string GitHubDownloadPrefix = "https://github.com/NishantKhatri1983/SnapTool/releases/download/";
    static readonly Regex InstallerName = new(@"^SnapTool-Setup-\d+\.\d+\.\d+\.exe$", RegexOptions.Compiled);

    static readonly HttpClient Http = CreateClient();

    static HttpClient CreateClient()
    {
        var c = new HttpClient { Timeout = TimeSpan.FromMinutes(5) };
        c.DefaultRequestHeaders.UserAgent.ParseAdd("SnapTool-updater");
        c.DefaultRequestHeaders.Accept.ParseAdd("application/vnd.github+json");
        return c;
    }

    /// <summary>The version of the running program (1.2.3).</summary>
    public static Version Current { get; } = ParseVersion(
        typeof(UpdateService).Assembly.GetCustomAttribute<AssemblyInformationalVersionAttribute>()?.InformationalVersion
        ?? typeof(UpdateService).Assembly.GetName().Version?.ToString()) ?? new Version(0, 0, 0);

    /// <summary>"v1.2.3", "1.2.3+abc123" or "1.2.3-beta" -> 1.2.3. Null if it isn't a version.</summary>
    public static Version? ParseVersion(string? text)
    {
        if (string.IsNullOrWhiteSpace(text)) return null;
        text = text.Trim().TrimStart('v', 'V');
        int cut = text.IndexOfAny(new[] { '+', '-', ' ' });
        if (cut >= 0) text = text[..cut];
        if (!Version.TryParse(text, out var v)) return null;
        return new Version(v.Major, Math.Max(v.Minor, 0), Math.Max(v.Build, 0));
    }

    /// <summary>
    /// Reads the "latest release" JSON. Returns the update if it's newer than <paramref name="current"/>, null if not.
    /// Pre-releases and drafts are ignored. Throws if the feed makes no sense.
    /// </summary>
    public static UpdateInfo? ParseFeed(string json, Version current, string feedUrl)
    {
        using var doc = JsonDocument.Parse(json);
        var root = doc.RootElement;
        if (root.TryGetProperty("draft", out var d) && d.ValueKind == JsonValueKind.True) return null;
        if (root.TryGetProperty("prerelease", out var p) && p.ValueKind == JsonValueKind.True) return null;

        string tag = root.GetProperty("tag_name").GetString() ?? "";
        var version = ParseVersion(tag) ?? throw new FormatException($"Release tag \"{tag}\" isn't a version number.");
        if (version <= current) return null;

        string page = root.TryGetProperty("html_url", out var h) ? h.GetString() ?? "" : "";
        foreach (var asset in root.GetProperty("assets").EnumerateArray())
        {
            string name = asset.GetProperty("name").GetString() ?? "";
            if (!InstallerName.IsMatch(name)) continue;
            string url = asset.GetProperty("browser_download_url").GetString() ?? "";
            string? sha = null;
            if (asset.TryGetProperty("digest", out var dg) && dg.GetString() is { } digest && digest.StartsWith("sha256:", StringComparison.OrdinalIgnoreCase))
                sha = digest[7..].ToLowerInvariant();
            if (!IsTrustedDownload(url, feedUrl)) throw new FormatException("The release's installer isn't hosted where expected: " + url);
            return new UpdateInfo(version, tag, name, url, sha, page);
        }
        throw new FormatException($"Release {tag} has no installer attached.");
    }

    /// <summary>The installer must come from this project's GitHub releases (or, for a test feed, from the feed's own host).</summary>
    static bool IsTrustedDownload(string url, string feedUrl)
    {
        if (url.StartsWith(GitHubDownloadPrefix, StringComparison.OrdinalIgnoreCase)) return true;
        return Uri.TryCreate(url, UriKind.Absolute, out var u) && Uri.TryCreate(feedUrl, UriKind.Absolute, out var f)
               && IsLocal(f) && IsLocal(u) && u.Port == f.Port;
    }

    static bool IsLocal(Uri u) => u.IsLoopback && u.Scheme == Uri.UriSchemeHttp;

    static string FeedUrl()
    {
        string url = App.Settings.UpdateFeedUrl?.Trim() ?? "";
        if (url.Length == 0) return DefaultFeed;
        // Only https, or plain http to this PC (for testing); never a plain-http feed from elsewhere.
        if (Uri.TryCreate(url, UriKind.Absolute, out var u) && (u.Scheme == Uri.UriSchemeHttps || IsLocal(u))) return url;
        return DefaultFeed;
    }

    /// <summary>Asks GitHub for the latest release. Null = up to date. Throws if it can't be reached.</summary>
    public static async Task<UpdateInfo?> CheckAsync(CancellationToken ct = default)
    {
        string feed = FeedUrl();
        string json = await Http.GetStringAsync(feed, ct).ConfigureAwait(false);
        return ParseFeed(json, Current, feed);
    }

    /// <summary>
    /// True when this copy was put there by the installer for the current user. Only then can the installer replace it
    /// without an administrator prompt, so only then is the update automatic.
    /// </summary>
    public static bool IsPerUserInstall()
    {
        try
        {
            string? exe = Environment.ProcessPath;
            if (exe == null) return false;
            string dir = Path.GetDirectoryName(exe)!;
            string programs = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Programs");
            return dir.StartsWith(programs, StringComparison.OrdinalIgnoreCase) && File.Exists(Path.Combine(dir, "unins000.exe"));
        }
        catch { return false; }
    }

    /// <summary>Downloads the installer and checks it against the checksum GitHub publishes for it. Returns its path.</summary>
    public static async Task<string> DownloadAsync(UpdateInfo update, CancellationToken ct = default)
    {
        if (update.Sha256 == null) throw new InvalidOperationException("The release has no checksum to verify the download against.");
        string dir = Path.Combine(Path.GetTempPath(), "SnapTool-Update");
        Directory.CreateDirectory(dir);
        string path = Path.Combine(dir, update.InstallerName);
        string part = path + ".part";

        using (var resp = await Http.GetAsync(update.InstallerUrl, HttpCompletionOption.ResponseHeadersRead, ct).ConfigureAwait(false))
        {
            resp.EnsureSuccessStatusCode();
            await using var src = await resp.Content.ReadAsStreamAsync(ct).ConfigureAwait(false);
            await using var dst = File.Create(part);
            await src.CopyToAsync(dst, ct).ConfigureAwait(false);
        }

        string actual;
        await using (var f = File.OpenRead(part)) actual = Convert.ToHexString(await SHA256.HashDataAsync(f, ct).ConfigureAwait(false)).ToLowerInvariant();
        if (actual != update.Sha256)
        {
            File.Delete(part);
            throw new InvalidDataException("The downloaded installer doesn't match its published checksum, so it was not run.");
        }
        File.Move(part, path, true);
        return path;
    }

    /// <summary>Starts the installer silently (progress bar only). It closes SnapTool, replaces it and starts the new one.</summary>
    public static void LaunchInstaller(string installerPath)
    {
        string log = Path.Combine(SettingsStore.Folder, "update-install.log"); // what the installer did, in case an update doesn't apply
        Process.Start(new ProcessStartInfo(installerPath, $"/SILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS \"/LOG={log}\"") { UseShellExecute = true });
    }

    /// <summary>Another SnapTool process (e.g. a stand-alone editor opened from Explorer) would be closed by the installer too.</summary>
    public static bool OtherInstancesRunning()
    {
        try { return Process.GetProcessesByName(Path.GetFileNameWithoutExtension(Environment.ProcessPath ?? "SnapTool")).Count(p => p.Id != Environment.ProcessId) > 0; }
        catch { return false; }
    }
}
