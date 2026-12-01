using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
using System.Threading.Tasks;
using SD = System.Drawing;

namespace SnapTool.Recording;

internal sealed class RecordOptions
{
    public int Fps = 30;
    public bool ShowCursor = true;
    public bool SystemAudio = true;
    public bool Microphone;
    public string? MicrophoneId;
}

internal sealed record RecordResult(string Path, TimeSpan Duration, long Bytes, int Frames, string? Problem);

/// <summary>
/// Records a fixed screen area to an MP4. A video thread grabs the area at the chosen frame rate, an audio thread (if
/// sound is wanted) mixes the PC's sound and the microphone, and both feed one Media Foundation writer on a shared clock.
/// </summary>
internal sealed class ScreenRecorder : IDisposable
{
    [DllImport("winmm.dll")] static extern uint timeBeginPeriod(uint ms);
    [DllImport("winmm.dll")] static extern uint timeEndPeriod(uint ms);

    public const int MinSize = 32, MaxPixels = 4096 * 2304;

    readonly SD.Rectangle _area;
    readonly RecordOptions _opt;
    readonly RecordClock _clock = new();
    readonly List<string> _warnings = new();
    Mp4Writer? _writer;
    AudioMixer? _audio;
    Thread? _video;
    volatile bool _stop;
    string? _error;
    int _frames;
    double _grabMs, _writeMs;

    public string Path { get; }
    public int Width { get; }
    public int Height { get; }
    public bool HasSystemAudio => _audio?.HasSystem ?? false;
    public bool HasMicrophone => _audio?.HasMic ?? false;
    public bool SystemMuted { get => _audio?.SystemMuted ?? false; set { if (_audio != null) _audio.SystemMuted = value; } }
    public bool MicrophoneMuted { get => _audio?.MicMuted ?? false; set { if (_audio != null) _audio.MicMuted = value; } }
    /// <summary>Loudest audio sample recorded (0..32767), for checking that the sound isn't silent.</summary>
    public int AudioPeak => _audio?.Peak ?? 0;
    public bool Paused => _clock.Paused;
    public TimeSpan Elapsed => TimeSpan.FromTicks(Math.Max(0, _clock.NowHns));
    public event Action<string>? Warning;

    public ScreenRecorder(SD.Rectangle area, string path, RecordOptions options)
    {
        // H.264 wants even sizes.
        Width = area.Width & ~1;
        Height = area.Height & ~1;
        if (Width < MinSize || Height < MinSize) throw new InvalidOperationException($"The area is too small to record (at least {MinSize} × {MinSize} pixels).");
        if ((long)Width * Height > MaxPixels) throw new InvalidOperationException("The area is too large to record (the limit is about 4K).");
        _area = new SD.Rectangle(area.X, area.Y, Width, Height);
        Path = path;
        _opt = options;
        _opt.Fps = Math.Clamp(_opt.Fps, 5, 60);
    }

    public static string NextPath(string folder)
    {
        Directory.CreateDirectory(folder);
        string stem = "Rec_" + DateTime.Now.ToString("yyyy-MM-dd_HH-mm-ss");
        string path = System.IO.Path.Combine(folder, stem + ".mp4");
        for (int i = 2; File.Exists(path); i++) path = System.IO.Path.Combine(folder, $"{stem}_{i}.mp4");
        return path;
    }

    /// <summary>Opens the file and starts recording. Throws if the encoder can't be set up.</summary>
    public void Start()
    {
        int bitrate = (int)Math.Clamp((long)Width * Height * _opt.Fps / 10, 2_000_000, 24_000_000); // ~0.1 bit per pixel and frame
        bool wantAudio = _opt.SystemAudio || _opt.Microphone;
        // Media Foundation objects are free-threaded. Create the writer on a worker (MTA) thread, not the UI's STA thread,
        // or Windows would try to marshal it to the video and audio threads and fail.
        _writer = Task.Run(() =>
        {
            try
            {
                return new Mp4Writer(Path, Width, Height, _opt.Fps, bitrate, wantAudio, hardware: true);
            }
            catch (Exception ex)
            {
                Log.Write("Hardware video encoder not usable, trying software: " + ex.Message);
                try { File.Delete(Path); } catch { }
                return new Mp4Writer(Path, Width, Height, _opt.Fps, bitrate, wantAudio, hardware: false);
            }
        }).GetAwaiter().GetResult();

        if (wantAudio)
        {
            _audio = new AudioMixer(_clock, _opt.SystemAudio, _opt.Microphone, _opt.MicrophoneId);
            _audio.Warning += AddWarning;
            _audio.Chunk += (pcm, count, time, dur) =>
            {
                try { _writer?.WriteAudio(pcm, count, time, dur); }
                catch (Exception ex) { Fail(ex); }
            };
            _audio.Start(); // opening the devices takes a moment, so the clock starts after it
            if (!_audio.HasSystem && !_audio.HasMic) AddWarning("No audio could be opened – recording video only.");
        }
        _clock.Start();
        _audio?.Begin();

        timeBeginPeriod(1);
        _video = new Thread(VideoLoop) { IsBackground = true, Name = "SnapTool video", Priority = ThreadPriority.AboveNormal };
        _video.Start();
        Log.Write($"Recording started: {Width}x{Height} @ {_opt.Fps} fps, {bitrate / 1000} kbit/s, " +
                  $"{(_writer.Hardware ? "hardware" : "software")} encoder, system sound {HasSystemAudio}, microphone {HasMicrophone}");
    }

    void AddWarning(string text)
    {
        lock (_warnings) _warnings.Add(text);
        Warning?.Invoke(text);
    }

    void Fail(Exception ex)
    {
        if (_error == null) { _error = ex.Message; Log.Write("Recording failed: " + ex); }
        _stop = true;
    }

    public void Pause() => _clock.Pause();
    public void Resume() => _clock.Resume();

    void VideoLoop()
    {
        try
        {
            using var grabber = new RegionGrabber(_area) { ShowCursor = _opt.ShowCursor };
            long freq = Stopwatch.Frequency;
            long interval = freq / _opt.Fps;
            long durationHns = 10_000_000L / _opt.Fps;
            long next = Stopwatch.GetTimestamp();
            var sw = new Stopwatch();
            while (!_stop)
            {
                long now = Stopwatch.GetTimestamp();
                if (now < next)
                {
                    long ms = (next - now) * 1000 / freq;
                    if (ms > 1) Thread.Sleep((int)ms - 1);
                    while (Stopwatch.GetTimestamp() < next && !_stop) Thread.SpinWait(40);
                    continue;
                }
                if (_clock.Paused) { Thread.Sleep(15); next = Stopwatch.GetTimestamp(); continue; }

                long stamp = _clock.ToHns(Stopwatch.GetTimestamp());
                sw.Restart();
                grabber.Snap();
                _grabMs += sw.Elapsed.TotalMilliseconds;
                sw.Restart();
                _writer!.WriteVideo(grabber.CopyTo, Math.Max(0, stamp), durationHns);
                _writeMs += sw.Elapsed.TotalMilliseconds;
                _frames++;

                next += interval;
                long late = Stopwatch.GetTimestamp() - next;
                if (late > interval * 3) next = Stopwatch.GetTimestamp(); // can't keep up: don't try to catch up with a burst
            }
        }
        catch (Exception ex) { Fail(ex); }
    }

    /// <summary>Stops, finishes the file and says how it went.</summary>
    public Task<RecordResult> StopAsync() => Task.Run(() =>
    {
        _stop = true;
        _video?.Join(5000);
        timeEndPeriod(1);
        _audio?.Stop();
        string? problem = _error;
        try { _writer?.Finish(); }
        catch (Exception ex) { problem ??= ex.Message; Log.Write("Finishing the recording failed: " + ex); }
        double seconds = Math.Max(0, _clock.NowHns) / 1e7;
        Log.Write($"Recording stopped: {_frames} frames in {seconds:0.0} s, grab {_grabMs / Math.Max(1, _frames):0.0} ms, " +
                  $"encode hand-off {_writeMs / Math.Max(1, _frames):0.0} ms per frame, audio peak {AudioPeak}, audio placed {(_audio?.PlacedFrames ?? 0) / (double)AudioMixer.Rate:0.00} s" + (problem != null ? ", problem: " + problem : ""));
        long bytes = 0;
        try { bytes = new FileInfo(Path).Length; } catch { }
        string? note = problem;
        if (note == null) lock (_warnings) if (_warnings.Count > 0) note = string.Join(" ", _warnings);
        return new RecordResult(Path, TimeSpan.FromSeconds(seconds), bytes, _frames, note);
    });

    public void Dispose()
    {
        _stop = true;
        try { _audio?.Dispose(); } catch { }
        var writer = _writer;
        _writer = null;
        if (writer != null) try { Task.Run(writer.Dispose).Wait(8000); } catch { }
    }
}
