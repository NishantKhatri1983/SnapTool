using System;
using System.Collections.Generic;
using System.Collections.Specialized;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows;
using System.Windows.Media.Imaging;

namespace SnapTool;

/// <summary>
/// Several captures in quick succession end up in the clipboard together, so one Ctrl+V pastes all of them
/// (oldest first). The clipboard holds a single item, so that item carries the whole burst in several formats and
/// each app takes the one it prefers: HTML with every image (Word, Outlook, OneNote), a file list (chat apps, Teams,
/// browsers), and the newest image as a plain bitmap (Paint and other single-image targets).
/// </summary>
internal static class BurstClipboard
{
    [DllImport("user32.dll")] static extern uint GetClipboardSequenceNumber();

    static readonly List<string> _files = new();
    static long _lastTick;
    static uint _seq;

    /// <summary>Where captures go when they aren't saved to the save folder, so a file list can still point at them.</summary>
    internal static string TempFolder => Path.Combine(Path.GetTempPath(), "SnapTool", "burst");

    /// <summary>How many captures the clipboard holds right now (1 = just the one, as always).</summary>
    public static int Count => _files.Count;

    /// <summary>
    /// Copies the capture. Returns how many images the clipboard now carries: 1 for a normal capture, more when it
    /// followed the previous one within the burst window.
    /// </summary>
    public static int Copy(BitmapSource image, byte[] png, string? savedPath, AppSettings s)
    {
        int window = s.BurstSeconds;
        long now = Stopwatch.GetTimestamp();
        bool continues = window > 0 && _files.Count > 0
            && (now - _lastTick) * 1000.0 / Stopwatch.Frequency <= window * 1000.0
            && GetClipboardSequenceNumber() == _seq; // somebody else copied something in between: start over
        if (!continues) _files.Clear();

        if (window <= 0)
        {
            OutputService.CopyToClipboard(image, png);
            _seq = GetClipboardSequenceNumber();
            return 1;
        }

        string path = savedPath != null && File.Exists(savedPath) ? savedPath : WriteTemp(png);
        _files.Add(path);
        int max = Math.Clamp(s.BurstMax, 2, 30);
        while (_files.Count > max) _files.RemoveAt(0);

        if (_files.Count == 1) OutputService.CopyToClipboard(image, png);
        else OutputService.CopyToClipboard(image, png, Extra(_files));

        _lastTick = now;
        _seq = GetClipboardSequenceNumber();
        return _files.Count;
    }

    static string WriteTemp(byte[] png)
    {
        Directory.CreateDirectory(TempFolder);
        PurgeOld();
        string p = Path.Combine(TempFolder, "Snap_" + DateTime.Now.ToString("yyyy-MM-dd_HH-mm-ss-fff") + ".png");
        File.WriteAllBytes(p, png);
        return p;
    }

    /// <summary>Temp copies are only needed while they might still be pasted; drop the ones older than a day.</summary>
    static void PurgeOld()
    {
        try
        {
            foreach (var f in Directory.EnumerateFiles(TempFolder))
                if (DateTime.UtcNow - File.GetLastWriteTimeUtc(f) > TimeSpan.FromDays(1)) File.Delete(f);
        }
        catch { }
    }

    /// <summary>The extra clipboard formats for a burst: file list + HTML with all the images.</summary>
    static Action<DataObject> Extra(IReadOnlyList<string> files)
    {
        var list = files.ToArray();
        return data =>
        {
            var drop = new StringCollection();
            drop.AddRange(list);
            data.SetFileDropList(drop);
            data.SetData(DataFormats.Html, Html(list), false);
        };
    }

    /// <summary>CF_HTML (the clipboard's HTML flavour, with its byte-offset header) listing every image in order.</summary>
    internal static string Html(IReadOnlyList<string> files)
    {
        var body = new StringBuilder();
        foreach (var f in files)
        {
            try
            {
                string mime = Path.GetExtension(f).ToLowerInvariant() is ".jpg" or ".jpeg" ? "image/jpeg" : "image/png";
                body.Append("<p><img src=\"data:").Append(mime).Append(";base64,")
                    .Append(Convert.ToBase64String(File.ReadAllBytes(f))).Append("\"></p>");
            }
            catch { /* a file that vanished is skipped */ }
        }
        const string head = "<html><body>\r\n<!--StartFragment-->";
        const string tail = "<!--EndFragment-->\r\n</body></html>";
        string template = "Version:0.9\r\nStartHTML:{0:D10}\r\nEndHTML:{1:D10}\r\nStartFragment:{2:D10}\r\nEndFragment:{3:D10}\r\n";
        int headerLen = string.Format(template, 0, 0, 0, 0).Length; // ASCII, fixed width
        int startHtml = headerLen;
        int startFrag = startHtml + head.Length;
        int endFrag = startFrag + Encoding.UTF8.GetByteCount(body.ToString());
        int endHtml = endFrag + tail.Length;
        return string.Format(template, startHtml, endHtml, startFrag, endFrag) + head + body + tail;
    }
}
