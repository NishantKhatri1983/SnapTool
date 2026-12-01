using System;
using SD = System.Drawing;
using WF = System.Windows.Forms;

namespace SnapTool.Recording;

/// <summary>
/// Small always-on-top bar shown while recording: time, Pause, sound / microphone on-off and Stop. It never takes focus
/// and never appears in the recording itself.
/// </summary>
internal sealed class RecordPanelForm : WF.Form
{
    readonly SD.Rectangle _area;
    readonly WF.Label _status = new() { AutoSize = false, ForeColor = SD.Color.White, TextAlign = SD.ContentAlignment.MiddleLeft };
    readonly WF.Button _pause = Make("Pause"), _sound = Make("Sound on"), _mic = Make("Mic on"), _stop = Make("Stop");
    readonly bool _hasSound, _hasMic;
    bool _blink;

    public event Action? PauseClicked, SoundClicked, MicClicked, StopClicked;

    public RecordPanelForm(SD.Rectangle area, bool hasSound, bool hasMic)
    {
        _area = area;
        _hasSound = hasSound;
        _hasMic = hasMic;
        FormBorderStyle = WF.FormBorderStyle.None;
        StartPosition = WF.FormStartPosition.Manual;
        AutoScaleMode = WF.AutoScaleMode.None;
        ShowInTaskbar = false;
        TopMost = true;
        BackColor = SD.Color.FromArgb(32, 32, 32);
        _stop.BackColor = SD.Color.FromArgb(198, 40, 40);
        _pause.Click += (_, _) => PauseClicked?.Invoke();
        _sound.Click += (_, _) => SoundClicked?.Invoke();
        _mic.Click += (_, _) => MicClicked?.Invoke();
        _stop.Click += (_, _) => StopClicked?.Invoke();
        _sound.Visible = hasSound;
        _mic.Visible = hasMic;
        Controls.AddRange(new WF.Control[] { _status, _pause, _sound, _mic, _stop });
    }

    static WF.Button Make(string text) => new()
    {
        Text = text, FlatStyle = WF.FlatStyle.Flat, ForeColor = SD.Color.White, BackColor = SD.Color.FromArgb(70, 70, 70),
        Cursor = WF.Cursors.Hand, UseVisualStyleBackColor = false, FlatAppearance = { BorderSize = 0 },
    };

    protected override bool ShowWithoutActivation => true;

    protected override WF.CreateParams CreateParams
    {
        get
        {
            var cp = base.CreateParams;
            cp.ExStyle |= 0x80 | 0x08000000; // WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE
            return cp;
        }
    }

    protected override void OnHandleCreated(EventArgs e)
    {
        base.OnHandleCreated(e);
        Native.SetWindowDisplayAffinity(Handle, Native.WDA_EXCLUDEFROMCAPTURE); // never appears in the recording
    }

    protected override void WndProc(ref WF.Message m)
    {
        if (m.Msg == Native.WM_DPICHANGED) { m.Result = IntPtr.Zero; return; }
        base.WndProc(ref m);
    }

    protected override void OnLoad(EventArgs e)
    {
        base.OnLoad(e);
        float s = DeviceDpi / 96f;
        int pad = (int)(8 * s), bh = (int)(30 * s), gap = (int)(6 * s);
        int sw = (int)(150 * s), bw = (int)(76 * s), bwMic = (int)(78 * s);
        var font = new SD.Font("Segoe UI", 13 * s, SD.GraphicsUnit.Pixel);
        foreach (var c in new WF.Control[] { _status, _pause, _sound, _mic, _stop }) c.Font = font;
        _stop.Font = new SD.Font("Segoe UI Semibold", 13 * s, SD.GraphicsUnit.Pixel);

        int x = pad;
        _status.SetBounds(x, pad, sw, bh); x += sw + gap;
        _pause.SetBounds(x, pad, bw, bh); x += bw + gap;
        if (_hasSound) { _sound.SetBounds(x, pad, (int)(86 * s), bh); x += (int)(86 * s) + gap; }
        if (_hasMic) { _mic.SetBounds(x, pad, bwMic, bh); x += bwMic + gap; }
        _stop.SetBounds(x, pad, bw, bh); x += bw + pad;
        var size = new SD.Size(x, pad * 2 + bh);

        // Below the area if there's room, else above, else inside its bottom-right corner (never recorded anyway).
        var work = WF.Screen.FromRectangle(_area).WorkingArea;
        int left = Math.Clamp(_area.Left, work.Left, Math.Max(work.Left, work.Right - size.Width));
        int g = (int)(10 * s);
        int top = _area.Bottom + g + size.Height <= work.Bottom ? _area.Bottom + g
                : _area.Top - g - size.Height >= work.Top ? _area.Top - g - size.Height
                : _area.Bottom - size.Height - g * 2;
        if (top == _area.Bottom - size.Height - g * 2) left = Math.Max(work.Left, _area.Right - size.Width - g * 2);
        Bounds = new SD.Rectangle(left, top, size.Width, size.Height);
    }

    /// <summary>Refreshes the readout; called a few times a second.</summary>
    public void SetState(TimeSpan elapsed, bool paused, bool soundMuted, bool micMuted)
    {
        _blink = !_blink;
        string time = elapsed.TotalHours >= 1 ? elapsed.ToString(@"h\:mm\:ss") : elapsed.ToString(@"mm\:ss");
        _status.Text = (paused ? "❚❚ Paused  " : (_blink ? "●  " : "○  ") + "Recording  ") + time;
        _status.ForeColor = paused ? SD.Color.FromArgb(255, 183, 77) : SD.Color.White;
        _pause.Text = paused ? "Resume" : "Pause";
        _sound.Text = soundMuted ? "Sound off" : "Sound on";
        _mic.Text = micMuted ? "Mic off" : "Mic on";
        _sound.ForeColor = soundMuted ? SD.Color.FromArgb(255, 138, 128) : SD.Color.White;
        _mic.ForeColor = micMuted ? SD.Color.FromArgb(255, 138, 128) : SD.Color.White;
    }
}
