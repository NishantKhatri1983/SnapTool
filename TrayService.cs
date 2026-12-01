using System;
using System.Diagnostics;
using System.IO;
using System.Linq;
using Microsoft.Win32;
using WF = System.Windows.Forms;

namespace SnapTool;

/// <summary>Notification-area icon, its menu, and balloon/toast notifications.</summary>
/// <summary>"Start with Windows" via the per-user Run key.</summary>
public static class AutoStart
{
    const string RunKey = @"Software\Microsoft\Windows\CurrentVersion\Run";

    public static bool Enabled
    {
        get
        {
            using var key = Registry.CurrentUser.OpenSubKey(RunKey);
            return key?.GetValue("SnapTool") is string;
        }
        set
        {
            using var key = Registry.CurrentUser.CreateSubKey(RunKey);
            if (value) key.SetValue("SnapTool", $"\"{Environment.ProcessPath}\"");
            else key.DeleteValue("SnapTool", false);
        }
    }

    /// <summary>
    /// After the program has moved (e.g. an all-users install replaced by a per-user one), the sign-in entry would point at a
    /// file that no longer exists. Re-point it at this copy, but only then, so a portable copy never steals it.
    /// </summary>
    public static void RepairIfMoved()
    {
        try
        {
            using var key = Registry.CurrentUser.OpenSubKey(RunKey, true);
            if (key?.GetValue("SnapTool") is not string value || Environment.ProcessPath is not { } exe) return;
            string target = value.Trim().Trim('"');
            if (!File.Exists(target) && !string.Equals(target, exe, StringComparison.OrdinalIgnoreCase))
                key.SetValue("SnapTool", $"\"{exe}\"");
        }
        catch { /* registry unavailable: leave it */ }
    }
}

public sealed class TrayService : IDisposable
{
    readonly WF.NotifyIcon _icon;
    readonly WF.ToolStripMenuItem _captureItem, _scrollItem, _recordItem, _recentItem, _startupItem;
    Action? _balloonAction;

    /// <summary>Set by the recorder so the menu can say "Stop recording".</summary>
    public Func<bool>? IsRecording { get; set; }

    public event Action? CaptureRequested, ScrollCaptureRequested, RecordRequested, OpenLastRequested, OpenFileRequested, ExitRequested, CheckUpdatesRequested;
    public event Action<string>? OpenPathRequested;

    public TrayService()
    {
        var menu = new WF.ContextMenuStrip();
        _captureItem = new WF.ToolStripMenuItem("Capture", null, (_, _) => CaptureRequested?.Invoke()) { Font = new System.Drawing.Font(menu.Font, System.Drawing.FontStyle.Bold) };
        _scrollItem = new WF.ToolStripMenuItem("Scrolling capture", null, (_, _) => ScrollCaptureRequested?.Invoke());
        _recordItem = new WF.ToolStripMenuItem("Record screen", null, (_, _) => RecordRequested?.Invoke());
        _recentItem = new WF.ToolStripMenuItem("Recent captures");
        _startupItem = new WF.ToolStripMenuItem("Start with Windows", null, (_, _) => AutoStart.Enabled = !AutoStart.Enabled);
        menu.Items.Add(_captureItem);
        menu.Items.Add(_scrollItem);
        menu.Items.Add(_recordItem);
        menu.Items.Add(new WF.ToolStripSeparator());
        menu.Items.Add("Open last capture in editor", null, (_, _) => OpenLastRequested?.Invoke());
        menu.Items.Add(_recentItem);
        menu.Items.Add("Open image in editor…", null, (_, _) => OpenFileRequested?.Invoke());
        menu.Items.Add("Open captures folder", null, (_, _) => OpenFolder());
        menu.Items.Add(new WF.ToolStripSeparator());
        menu.Items.Add("Settings…", null, (_, _) => SettingsWindow.ShowSingle());
        menu.Items.Add("Edit settings.json (advanced)…", null, (_, _) => OpenSettingsFile());
        menu.Items.Add(_startupItem);
        menu.Items.Add($"Check for updates…  (v{UpdateService.Current})", null, (_, _) => CheckUpdatesRequested?.Invoke());
        menu.Items.Add(new WF.ToolStripSeparator());
        menu.Items.Add("Exit SnapTool", null, (_, _) => ExitRequested?.Invoke());
        menu.Opening += (_, _) => RefreshMenu();

        _icon = new WF.NotifyIcon
        {
            Icon = AppIcon.CreateTrayIcon(WF.SystemInformation.SmallIconSize.Width),
            Text = "SnapTool",
            ContextMenuStrip = menu,
            Visible = true,
        };
        // Single and double click each run the action chosen in Settings. When a double-click action is set, a single
        // click waits for the double-click time first, so a double click doesn't also trigger the single-click action.
        _clickTimer.Tick += (_, _) => { _clickTimer.Stop(); Run(App.Settings.TrayClickAction); };
        _icon.MouseClick += (_, e) =>
        {
            if (e.Button != WF.MouseButtons.Left) return;
            if (App.Settings.TrayDoubleClickAction == "None") { Run(App.Settings.TrayClickAction); return; }
            _clickTimer.Interval = WF.SystemInformation.DoubleClickTime;
            _clickTimer.Stop();
            _clickTimer.Start();
        };
        _icon.MouseDoubleClick += (_, e) =>
        {
            if (e.Button != WF.MouseButtons.Left) return;
            _clickTimer.Stop();
            Run(App.Settings.TrayDoubleClickAction);
        };
        _icon.BalloonTipClicked += (_, _) => _balloonAction?.Invoke();
    }

    readonly WF.Timer _clickTimer = new();

    void Run(string action)
    {
        switch (action)
        {
            case "Capture": CaptureRequested?.Invoke(); break;
            case "ScrollCapture": ScrollCaptureRequested?.Invoke(); break;
            case "Record": RecordRequested?.Invoke(); break;
            case "OpenEditor": OpenLastRequested?.Invoke(); break;
        }
    }

    void RefreshMenu()
    {
        var s = App.Settings;
        _captureItem.ShortcutKeyDisplayString = s.CaptureHotkey;
        _scrollItem.ShortcutKeyDisplayString = s.ScrollCaptureHotkey;
        _recordItem.ShortcutKeyDisplayString = s.RecordHotkey;
        _recordItem.Text = IsRecording?.Invoke() == true ? "Stop recording" : "Record screen";
        _startupItem.Checked = AutoStart.Enabled;

        _recentItem.DropDownItems.Clear();
        var folder = s.ResolvedSaveFolder;
        var files = Directory.Exists(folder)
            ? new DirectoryInfo(folder).EnumerateFiles()
                .Where(f => f.Extension.ToLowerInvariant() is ".png" or ".jpg" or ".jpeg" or ".bmp")
                .OrderByDescending(f => f.LastWriteTime).Take(12).ToList()
            : new();
        foreach (var f in files)
        {
            var path = f.FullName;
            _recentItem.DropDownItems.Add($"{f.Name}   ({f.LastWriteTime:g})", null, (_, _) => OpenPathRequested?.Invoke(path));
        }
        if (files.Count == 0) _recentItem.DropDownItems.Add(new WF.ToolStripMenuItem("(none yet)") { Enabled = false });
    }

    /// <summary>
    /// Normal messages go to our own single toast (<see cref="ToastWindow"/>): Windows queues balloons and shows each for
    /// ~5 s, so a burst of quick captures kept the corner covered until the whole queue had played out. Problems still use
    /// a real balloon, since those should stay up until read.
    /// </summary>
    public void ShowBalloon(string title, string text, Action? onClick = null, bool error = false)
    {
        if (!error)
        {
            ToastWindow.Notify(title, text, onClick);
            return;
        }
        _balloonAction = onClick;
        _icon.ShowBalloonTip(8000, title, text, WF.ToolTipIcon.Error);
    }

    public void SetStatus(string? text) => _icon.Text = text == null ? "SnapTool" : ("SnapTool – " + text)[..Math.Min(63, ("SnapTool – " + text).Length)];

    static void OpenFolder()
    {
        var folder = App.Settings.ResolvedSaveFolder;
        Directory.CreateDirectory(folder);
        Process.Start(new ProcessStartInfo("explorer.exe", $"\"{folder}\"") { UseShellExecute = true });
    }

    public static void OpenSettingsFile()
    {
        App.Store.Save(); // make sure every current option is written out
        Process.Start(new ProcessStartInfo("notepad.exe", $"\"{App.Store.FilePath}\"") { UseShellExecute = true });
    }

    public void Dispose()
    {
        _clickTimer.Dispose();
        ToastWindow.CloseAll();
        _icon.Visible = false;
        _icon.Dispose();
    }
}
