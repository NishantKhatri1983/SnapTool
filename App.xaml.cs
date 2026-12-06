using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Threading;
using Microsoft.Win32;
using SnapTool.Editor;
using SnapTool.Recording;

namespace SnapTool;

public partial class App : Application
{
    public static SettingsStore Store { get; } = new();
    public static AppSettings Settings => Store.Current;

    Mutex? _mutex;
    bool _ownsMutex;
    TrayService? _tray;
    HotkeyService? _hotkeys;
    CaptureController? _capture;
    RecordController? _record;

    protected override void OnStartup(StartupEventArgs e)
    {
        base.OnStartup(e);
        System.Windows.Forms.Application.EnableVisualStyles();
        Store.Load();

        // Developer helper: SnapTool.exe --write-icon path.ico
        int iconArg = Array.IndexOf(e.Args, "--write-icon");
        if (iconArg >= 0 && iconArg + 1 < e.Args.Length)
        {
            AppIcon.SaveIco(e.Args[iconArg + 1]);
            Shutdown();
            return;
        }

        // SnapTool.exe --selftest [folder]: automated checks, no desktop input needed.
        int testArg = Array.IndexOf(e.Args, "--selftest");
        if (testArg >= 0)
        {
            string dir = testArg + 1 < e.Args.Length ? e.Args[testArg + 1] : Path.Combine(Path.GetTempPath(), "SnapToolSelfTest");
            Dispatcher.BeginInvoke(async () => Shutdown(await SelfTest.Run(dir) ? 0 : 1));
            return;
        }

        // SnapTool.exe --burst-demo folder [count]: leaves a burst of numbered test captures in the clipboard.
        int demoArg = Array.IndexOf(e.Args, "--burst-demo");
        if (demoArg >= 0 && demoArg + 1 < e.Args.Length)
        {
            int count = demoArg + 2 < e.Args.Length && int.TryParse(e.Args[demoArg + 2], out var c) ? c : 3;
            SelfTest.BurstDemo(e.Args[demoArg + 1], count);
            Shutdown();
            return;
        }

        // "SnapTool.exe picture.png" opens just the editor (works while the tray app is running too).
        var file = e.Args.FirstOrDefault(a => !a.StartsWith("--") && File.Exists(a));
        if (file != null)
        {
            ShutdownMode = ShutdownMode.OnLastWindowClose;
            var editor = EditorWindow.OpenFile(file);
            if (editor == null) Shutdown(); else editor.Show();
            return;
        }

        _mutex = new Mutex(true, @"Local\SnapTool.SingleInstance", out _ownsMutex);
        if (!_ownsMutex)
        {
            MessageBox.Show("SnapTool is already running – look for its icon in the notification area.", "SnapTool");
            Shutdown();
            return;
        }

        _tray = new TrayService();
        _capture = new CaptureController(_tray);
        _tray.CaptureRequested += () => _capture.Start(false, 250);
        _tray.ScrollCaptureRequested += () => _capture.Start(true, 250);
        _record = new RecordController(_tray);
        _tray.IsRecording = () => _record.IsRecording;
        _tray.RecordRequested += () => _record.Toggle(250);
        _tray.OpenLastRequested += () => _capture.OpenLast();
        _tray.OpenPathRequested += path => EditorWindow.OpenFile(path)?.Show();
        _tray.OpenFileRequested += OpenFileDialog;
        _tray.ExitRequested += () => Shutdown();

        _hotkeys = new HotkeyService();
        var errors = RegisterHotkeys();

        Store.Changed += () => Dispatcher.BeginInvoke(() =>
        {
            var errs = RegisterHotkeys();
            if (Store.LastError != null) errs.Insert(0, "settings.json has an error: " + Store.LastError);
            _tray.ShowBalloon(errs.Count == 0 ? "Settings reloaded" : "Settings problem",
                errs.Count == 0 ? $"Capture: {Settings.CaptureHotkey}" : string.Join("\n", errs), null, errs.Count > 0);
        });
        Store.Watch();

        if (Store.LastError != null) errors.Insert(0, "settings.json has an error: " + Store.LastError);
        if (errors.Count > 0) _tray.ShowBalloon("SnapTool started with problems", string.Join("\n", errors), null, true);
        else if (!e.Args.Contains("--quiet")) _tray.ShowBalloon("SnapTool is running", $"Press {Settings.CaptureHotkey} to capture.");

        if (e.Args.Contains("--capture")) _capture.Start(false, 300);
        MemoryTrim.Soon();

        AutoStart.RepairIfMoved();
        if (e.Args.Contains("--updated"))
        {
            try { Directory.Delete(Path.Combine(Path.GetTempPath(), "SnapTool-Update"), true); } catch { /* already gone */ }
            Log.Write($"Updated to {UpdateService.Current}");
            _tray.ShowBalloon($"SnapTool updated to {UpdateService.Current}", "Your settings were kept.");
        }
        _tray.CheckUpdatesRequested += () => CheckForUpdatesInteractive();
        StartUpdateChecks();
    }

    // ---------- updates ----------

    DispatcherTimer? _updateTimer, _retryTimer;
    UpdateInfo? _pending;      // a newer release that hasn't been installed yet
    Version? _announced;       // the version we've already told the user about
    bool _updating;

    void StartUpdateChecks()
    {
        // First look shortly after start-up (not while Windows is still busy signing in), then once a day.
        _updateTimer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(45) };
        _updateTimer.Tick += async (_, _) =>
        {
            _updateTimer.Interval = TimeSpan.FromHours(24);
            if (!Settings.CheckForUpdates) return;
            try
            {
                var update = await UpdateService.CheckAsync();
                Log.Write(update == null ? $"Update check: {UpdateService.Current} is current" : $"Update check: {update.Version} is available");
                if (update != null) OnUpdateFound(update);
            }
            catch (Exception ex) { Log.Write("Update check failed: " + ex.Message); } // offline etc.: just try again tomorrow
        };
        _updateTimer.Start();
    }

    void OnUpdateFound(UpdateInfo update)
    {
        _pending = update;
        bool auto = Settings.InstallUpdatesAutomatically && UpdateService.IsPerUserInstall() && update.Sha256 != null;
        if (auto)
        {
            TryAutoInstall();
            return;
        }
        if (_announced == update.Version) return;
        _announced = update.Version;
        _tray!.ShowBalloon($"SnapTool {update.Version} is available", "Click to update. Your settings are kept.", () => _ = InstallPendingAsync(true));
    }

    /// <summary>Installs the update by itself, but only while nothing could be lost: no editor, no open capture.</summary>
    void TryAutoInstall()
    {
        if (_pending == null || _updating) return;
        if (IsBusy())
        {
            if (_announced != _pending.Version)
            {
                _announced = _pending.Version;
                _tray!.ShowBalloon($"SnapTool {_pending.Version} is ready", "It will install when you've closed the editor.", () => _ = InstallPendingAsync(true));
            }
            _retryTimer ??= new DispatcherTimer { Interval = TimeSpan.FromMinutes(2) };
            _retryTimer.Tick -= RetryTick;
            _retryTimer.Tick += RetryTick;
            _retryTimer.Start();
            return;
        }
        _ = InstallPendingAsync(false);
    }

    void RetryTick(object? sender, EventArgs e)
    {
        _retryTimer?.Stop();
        TryAutoInstall();
    }

    bool IsBusy() =>
        _capture?.IsBusy == true
        || _record?.IsRecording == true
        || Windows.OfType<Window>().Any(w => w.IsVisible && w is not ToastWindow)
        || UpdateService.OtherInstancesRunning();

    async Task InstallPendingAsync(bool userInitiated)
    {
        if (_updating || _pending is not { } update) return;
        // A copy that isn't the per-user installed one (portable exe, old all-users install) can't be replaced silently.
        if (!UpdateService.IsPerUserInstall() || update.Sha256 == null)
        {
            if (!string.IsNullOrEmpty(update.PageUrl))
                Process.Start(new ProcessStartInfo(update.PageUrl) { UseShellExecute = true });
            return;
        }
        if (userInitiated)
        {
            // Closing an editor asks about unsaved markup; if the user cancels, the update waits.
            foreach (var editor in Windows.OfType<EditorWindow>().ToList())
            {
                editor.Close();
                if (editor.IsVisible) return;
            }
        }
        _updating = true;
        try
        {
            _tray!.ShowBalloon($"Updating SnapTool to {update.Version}", "Downloading…");
            string installer = await UpdateService.DownloadAsync(update);
            Log.Write($"Installing {update.Version} from {installer}");
            _tray.ShowBalloon($"Installing SnapTool {update.Version}", "SnapTool restarts in a moment.");
            UpdateService.LaunchInstaller(installer);
            await Task.Delay(1500);
            Shutdown(); // the installer closes anything left, replaces the program and starts the new version
        }
        catch (Exception ex)
        {
            _updating = false;
            Log.Write("Update failed: " + ex);
            _tray!.ShowBalloon("SnapTool update failed", ex.Message + "\nSnapTool keeps running the current version.", null, true);
        }
    }

    /// <summary>"Check for updates" from the tray menu or Settings: always answers, and offers to install.</summary>
    public async void CheckForUpdatesInteractive(Action<string>? status = null)
    {
        if (_tray == null) // a stand-alone editor window (opened from Explorer): only the tray instance updates the program
        {
            status?.Invoke("Updates are handled by the SnapTool tray app, which isn't running in this window.");
            return;
        }
        status?.Invoke("Checking…");
        try
        {
            var update = await UpdateService.CheckAsync();
            if (update == null)
            {
                string upToDate = $"SnapTool {UpdateService.Current} is up to date.";
                status?.Invoke(upToDate);
                if (status == null) _tray!.ShowBalloon("No update", upToDate);
                return;
            }
            _pending = update;
            status?.Invoke($"{update.Version} is available.");
            string how = UpdateService.IsPerUserInstall() && update.Sha256 != null
                ? "SnapTool will restart to install it; your settings are kept."
                : "It will open the download page.";
            var answer = MessageBox.Show($"SnapTool {update.Version} is available (you have {UpdateService.Current}).\n\nInstall it now? {how}",
                "SnapTool update", MessageBoxButton.YesNo, MessageBoxImage.Question);
            if (answer == MessageBoxResult.Yes) await InstallPendingAsync(true);
        }
        catch (Exception ex)
        {
            Log.Write("Update check failed: " + ex.Message);
            status?.Invoke("Couldn't check: " + ex.Message);
            if (status == null) _tray!.ShowBalloon("Couldn't check for updates", ex.Message, null, true);
        }
    }

    public static App Instance => (App)Current;

    /// <summary>True in the tray instance (the one that owns the global hotkeys).</summary>
    public bool OwnsHotkeys => _hotkeys != null;

    /// <summary>Stops the global hotkeys, e.g. while the user records a new one.</summary>
    public void SuspendHotkeys() => _hotkeys?.UnregisterAll();

    /// <summary>Registers the hotkeys from the current settings; returns problems, if any.</summary>
    public List<string> ResumeHotkeys() => _hotkeys == null ? new List<string>() : RegisterHotkeys();

    List<string> RegisterHotkeys()
    {
        var errors = new List<string>();
        _hotkeys!.UnregisterAll();
        if (!string.IsNullOrWhiteSpace(Settings.CaptureHotkey) &&
            !_hotkeys.Register(Settings.CaptureHotkey, () => _capture!.Start(false), out var e1)) errors.Add(e1);
        if (!string.IsNullOrWhiteSpace(Settings.ScrollCaptureHotkey) &&
            !_hotkeys.Register(Settings.ScrollCaptureHotkey, () => _capture!.Start(true), out var e2)) errors.Add(e2);
        if (!string.IsNullOrWhiteSpace(Settings.RecordHotkey) &&
            !_hotkeys.Register(Settings.RecordHotkey, () => _record!.Toggle(), out var e3)) errors.Add(e3);
        return errors;
    }

    static void OpenFileDialog()
    {
        var dlg = new OpenFileDialog
        {
            Filter = "Images|*.png;*.jpg;*.jpeg;*.bmp;*.gif|All files|*.*",
            InitialDirectory = Directory.Exists(Settings.ResolvedSaveFolder) ? Settings.ResolvedSaveFolder : "",
        };
        if (dlg.ShowDialog() == true) EditorWindow.OpenFile(dlg.FileName)?.Show();
    }

    protected override void OnExit(ExitEventArgs e)
    {
        _record?.StopAndWait(); // finish the MP4 of a recording that's still running
        _hotkeys?.Dispose();
        _tray?.Dispose();
        if (_ownsMutex) _mutex?.ReleaseMutex();
        base.OnExit(e);
    }
}
