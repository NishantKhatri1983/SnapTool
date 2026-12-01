using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Threading.Tasks;
using SD = System.Drawing;
using WF = System.Windows.Forms;

namespace SnapTool.Recording;

/// <summary>Hotkey -> pick the area -> record (bar with Pause / Stop) -> save an MP4 and say so.</summary>
internal sealed class RecordController
{
    readonly TrayService _tray;
    ScreenRecorder? _rec;
    ScrollBorderForm? _border;
    RecordPanelForm? _panel;
    WF.Timer? _timer;
    bool _starting, _stopping;

    public RecordController(TrayService tray) => _tray = tray;

    /// <summary>True from choosing the area until the file is finished.</summary>
    public bool IsRecording => _rec != null || _starting || _stopping;

    /// <summary>Hotkey / menu: start a recording, or stop the running one.</summary>
    public void Toggle(int delayMs = 0)
    {
        if (_rec != null) { Stop(); return; }
        if (_starting || _stopping) return;
        Start(delayMs);
    }

    async void Start(int delayMs)
    {
        _starting = true;
        try
        {
            if (delayMs > 0) await Task.Delay(delayMs); // let a menu disappear first
            var s = App.Settings;
            var vs = ScreenGrabber.VirtualScreen;
            OverlayResult? result;
            using (var shot = ScreenGrabber.Capture(vs))
            {
                var windows = ScreenGrabber.GetWindows();
                using var overlay = new OverlayForm(shot, vs, windows, s, false, record: true);
                overlay.ShowDialog();
                result = overlay.Result;
            }
            if (result == null) return;
            await Task.Delay(250); // overlay fully gone, so its dimming isn't in the first frames
            await BeginAsync(result.Rect);
        }
        catch (Exception ex)
        {
            Log.Write("Recording could not start: " + ex);
            _tray.ShowBalloon("Couldn't start recording", ex.Message, null, error: true);
        }
        finally { _starting = false; }
    }

    /// <summary>The finished recording (set when a recording has been stopped), for the self-test.</summary>
    internal RecordResult? LastResult { get; private set; }

    /// <summary>Starts recording the given screen area, with the frame and the control bar.</summary>
    internal Task BeginAsync(SD.Rectangle area)
    {
        var s = App.Settings;
        try
        {
            var opt = new RecordOptions
            {
                Fps = s.RecordFps,
                ShowCursor = s.RecordShowCursor,
                SystemAudio = s.RecordSystemAudio,
                Microphone = s.RecordMicrophone,
                MicrophoneId = s.RecordMicrophoneId,
            };
            var rec = new ScreenRecorder(area, ScreenRecorder.NextPath(s.ResolvedRecordFolder), opt);
            rec.Warning += text => App.Instance.Dispatcher.BeginInvoke(() => _tray.ShowBalloon("Recording", text));
            ToastWindow.HideFromCapture = true; // a notification must not end up in the video
            try { rec.Start(); }
            catch { rec.Dispose(); throw; }
            _rec = rec;

            var rect = new SD.Rectangle(area.X, area.Y, rec.Width, rec.Height);
            _border = new ScrollBorderForm(rect, SD.Color.FromArgb(229, 57, 53));
            _panel = new RecordPanelForm(rect, rec.HasSystemAudio, rec.HasMicrophone);
            _panel.StopClicked += () => _ = StopAsync();
            _panel.PauseClicked += () => { if (rec.Paused) rec.Resume(); else rec.Pause(); Refresh(); };
            _panel.SoundClicked += () => { rec.SystemMuted = !rec.SystemMuted; Refresh(); };
            _panel.MicClicked += () => { rec.MicrophoneMuted = !rec.MicrophoneMuted; Refresh(); };
            _border.Show();
            _panel.Show();
            _timer = new WF.Timer { Interval = 500 };
            _timer.Tick += (_, _) => Refresh();
            _timer.Start();
            Refresh();
        }
        catch (Exception ex)
        {
            Log.Write("Recording could not start: " + ex);
            CloseUi();
            ToastWindow.HideFromCapture = false;
            _rec = null;
            _tray.ShowBalloon("Couldn't start recording", ex.Message, null, error: true);
        }
        return Task.CompletedTask;
    }

    void Refresh()
    {
        var rec = _rec;
        if (rec == null || _panel == null) return;
        _panel.SetState(rec.Elapsed, rec.Paused, rec.SystemMuted, rec.MicrophoneMuted);
        string t = rec.Elapsed.ToString(rec.Elapsed.TotalHours >= 1 ? @"h\:mm\:ss" : @"mm\:ss");
        _tray.SetStatus((rec.Paused ? "recording paused " : "recording ") + t);
    }

    void CloseUi()
    {
        _timer?.Stop();
        _timer?.Dispose();
        _timer = null;
        try { _panel?.Close(); _panel?.Dispose(); } catch { }
        try { _border?.Close(); _border?.Dispose(); } catch { }
        _panel = null;
        _border = null;
    }

    void Stop() => _ = StopAsync();

    internal async Task StopAsync()
    {
        var rec = _rec;
        if (rec == null || _stopping) return;
        _stopping = true;
        _rec = null;
        CloseUi();
        _tray.SetStatus("saving recording…");
        try
        {
            var r = await rec.StopAsync();
            LastResult = r;
            rec.Dispose();
            ToastWindow.HideFromCapture = false;
            _tray.SetStatus(null);
            if (r.Frames == 0 || r.Bytes == 0)
            {
                try { File.Delete(r.Path); } catch { }
                _tray.ShowBalloon("Recording failed", r.Problem ?? "Nothing was recorded.", null, error: true);
                return;
            }
            string length = r.Duration.ToString(r.Duration.TotalHours >= 1 ? @"h\:mm\:ss" : @"m\:ss");
            string detail = $"{length}  •  {Size(r.Bytes)}  •  {Path.GetFileName(r.Path)}";
            if (r.Problem != null) _tray.ShowBalloon("Recording saved, with a problem", r.Problem + "\n" + detail, () => Play(r.Path), error: true);
            else if (App.Settings.ShowNotification) _tray.ShowBalloon("Recording saved", detail, () => Play(r.Path));
        }
        catch (Exception ex)
        {
            Log.Write("Stopping the recording failed: " + ex);
            ToastWindow.HideFromCapture = false;
            _tray.SetStatus(null);
            _tray.ShowBalloon("Recording problem", ex.Message, null, error: true);
        }
        finally
        {
            _stopping = false;
            MemoryTrim.Soon();
        }
    }

    /// <summary>On exit: finish the file so a recording in progress isn't lost.</summary>
    public void StopAndWait()
    {
        var rec = _rec;
        if (rec == null) return;
        _rec = null;
        CloseUi();
        try { rec.StopAsync().Wait(8000); rec.Dispose(); } catch (Exception ex) { Log.Write("Stopping the recording on exit failed: " + ex.Message); }
    }

    static string Size(long bytes) => bytes >= 1 << 20 ? $"{bytes / 1048576.0:0.#} MB" : $"{Math.Max(1, bytes / 1024)} KB";

    static void Play(string path)
    {
        try { if (File.Exists(path)) Process.Start(new ProcessStartInfo(path) { UseShellExecute = true }); }
        catch (Exception ex) { Log.Write("Opening the recording failed: " + ex.Message); }
    }
}
