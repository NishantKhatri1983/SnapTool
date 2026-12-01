using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Threading;

namespace SnapTool.Recording;

// ---- Windows Core Audio (WASAPI), just what recording needs ----

[ComImport, Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDeviceEnumerator
{
    void EnumAudioEndpoints(int dataFlow, int stateMask, out IMMDeviceCollection devices);
    void GetDefaultAudioEndpoint(int dataFlow, int role, out IMMDevice device);
    void GetDevice([MarshalAs(UnmanagedType.LPWStr)] string id, out IMMDevice device);
    void RegisterEndpointNotificationCallback(IntPtr client);
    void UnregisterEndpointNotificationCallback(IntPtr client);
}

[ComImport, Guid("0BD7A1BE-7A1A-44DB-8397-CC5392387B5E"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDeviceCollection
{
    void GetCount(out int count);
    void Item(int index, out IMMDevice device);
}

[ComImport, Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDevice
{
    void Activate(ref Guid iid, int clsCtx, IntPtr activationParams, [MarshalAs(UnmanagedType.IUnknown)] out object iface);
    void OpenPropertyStore(int access, out IPropertyStore store);
    void GetId([MarshalAs(UnmanagedType.LPWStr)] out string id);
    void GetState(out int state);
}

[ComImport, Guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IPropertyStore
{
    void GetCount(out int count);
    void GetAt(int index, out PropertyKey key);
    void GetValue(ref PropertyKey key, out PropVariant value);
    void SetValue(); void Commit();
}

[StructLayout(LayoutKind.Sequential)]
struct PropertyKey { public Guid Id; public int Pid; }

[StructLayout(LayoutKind.Sequential)]
struct PropVariant { public ushort Type, R1, R2, R3; public IntPtr Data1, Data2; }

[ComImport, Guid("1CB9AD4C-DBFA-4C32-B178-C2F568A703B2"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IAudioClient
{
    void Initialize(int shareMode, uint streamFlags, long bufferDuration, long periodicity, IntPtr format, IntPtr sessionGuid);
    void GetBufferSize(out uint frames);
    void GetStreamLatency(out long latency);
    void GetCurrentPadding(out uint frames);
    void IsFormatSupported(int shareMode, IntPtr format, out IntPtr closest);
    void GetMixFormat(out IntPtr format);
    void GetDevicePeriod(out long defaultPeriod, out long minimumPeriod);
    void Start();
    void Stop();
    void Reset();
    void SetEventHandle(IntPtr handle);
    void GetService(ref Guid iid, [MarshalAs(UnmanagedType.IUnknown)] out object service);
}

[ComImport, Guid("C8ADBD64-E71E-48A0-A4DE-185C395CD317"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IAudioCaptureClient
{
    void GetBuffer(out IntPtr data, out uint frames, out uint flags, out ulong devicePosition, out ulong qpcPosition);
    void ReleaseBuffer(uint frames);
    void GetNextPacketSize(out uint frames);
}

[ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")]
class MMDeviceEnumeratorCom { }

internal sealed record AudioDevice(string Id, string Name);

internal static class AudioDevices
{
    const int Render = 0, Capture = 1, Active = 1, Console = 0;
    static readonly PropertyKey FriendlyName = new() { Id = new Guid("a45c254e-df1c-4efd-8020-67d146a850e0"), Pid = 14 };

    [DllImport("ole32.dll")] static extern int PropVariantClear(ref PropVariant pv);

    static IMMDeviceEnumerator Enumerator() => (IMMDeviceEnumerator)new MMDeviceEnumeratorCom();

    /// <summary>Active microphones / line inputs, default one first.</summary>
    public static List<AudioDevice> Microphones()
    {
        var list = new List<AudioDevice>();
        try
        {
            var en = Enumerator();
            string? defaultId = null;
            try { en.GetDefaultAudioEndpoint(Capture, Console, out var d); d.GetId(out defaultId); } catch { /* none */ }
            en.EnumAudioEndpoints(Capture, Active, out var coll);
            coll.GetCount(out int n);
            for (int i = 0; i < n; i++)
            {
                coll.Item(i, out var dev);
                dev.GetId(out string id);
                list.Add(new AudioDevice(id, NameOf(dev)));
            }
            list.Sort((a, b) => (b.Id == defaultId ? 1 : 0) - (a.Id == defaultId ? 1 : 0));
        }
        catch (Exception ex) { Log.Write("Listing microphones failed: " + ex.Message); }
        return list;
    }

    static string NameOf(IMMDevice dev)
    {
        try
        {
            dev.OpenPropertyStore(0, out var store);
            var key = FriendlyName;
            store.GetValue(ref key, out var pv);
            string name = pv.Type == 31 ? Marshal.PtrToStringUni(pv.Data1) ?? "" : "";
            PropVariantClear(ref pv);
            return name.Length > 0 ? name : "Audio device";
        }
        catch { return "Audio device"; }
    }

    /// <summary>Opens the speakers' loopback (what you hear) or a microphone as a 48 kHz stereo 16-bit capture stream.</summary>
    internal static (IAudioClient Client, IAudioCaptureClient Capture) Open(bool loopback, string? micId)
    {
        var en = Enumerator();
        IMMDevice dev;
        if (loopback) en.GetDefaultAudioEndpoint(Render, Console, out dev);
        else if (!string.IsNullOrWhiteSpace(micId))
        {
            try { en.GetDevice(micId, out dev); }
            catch { en.GetDefaultAudioEndpoint(Capture, Console, out dev); } // that mic isn't plugged in: use the default one
        }
        else en.GetDefaultAudioEndpoint(Capture, Console, out dev);

        var iid = new Guid("1CB9AD4C-DBFA-4C32-B178-C2F568A703B2");
        dev.Activate(ref iid, 23, IntPtr.Zero, out object o); // CLSCTX_ALL
        var client = (IAudioClient)o;

        // Ask Windows for our format and let it convert (shared mode, any device).
        var fmt = Marshal.AllocHGlobal(18);
        try
        {
            Marshal.WriteInt16(fmt, 0, 1);                                          // WAVE_FORMAT_PCM
            Marshal.WriteInt16(fmt, 2, (short)AudioMixer.Channels);
            Marshal.WriteInt32(fmt, 4, AudioMixer.Rate);
            Marshal.WriteInt32(fmt, 8, AudioMixer.Rate * AudioMixer.Channels * 2);
            Marshal.WriteInt16(fmt, 12, (short)(AudioMixer.Channels * 2));
            Marshal.WriteInt16(fmt, 14, 16);
            Marshal.WriteInt16(fmt, 16, 0);
            uint flags = 0x80000000 | 0x08000000;                                    // AUTOCONVERTPCM | SRC_DEFAULT_QUALITY
            if (loopback) flags |= 0x00020000;                                       // LOOPBACK
            client.Initialize(0, flags, 10_000_000, 0, fmt, IntPtr.Zero);            // shared, 1 s buffer
        }
        finally { Marshal.FreeHGlobal(fmt); }

        var cid = new Guid("C8ADBD64-E71E-48A0-A4DE-185C395CD317");
        client.GetService(ref cid, out object cap);
        return (client, (IAudioCaptureClient)cap);
    }
}

/// <summary>Time on the recording's own clock: starts at zero, stands still while paused.</summary>
internal sealed class RecordClock
{
    long _start, _pausedTicks, _pauseBegan;
    volatile bool _paused;

    public void Start() => _start = Stopwatch.GetTimestamp();
    public bool Paused => _paused;

    public void Pause()
    {
        if (_paused) return;
        _pauseBegan = Stopwatch.GetTimestamp();
        _paused = true;
    }

    public void Resume()
    {
        if (!_paused) return;
        _pausedTicks += Stopwatch.GetTimestamp() - _pauseBegan;
        _paused = false;
    }

    /// <summary>A Stopwatch timestamp as a time on the recording (100 ns units).</summary>
    public long ToHns(long stopwatchTicks) => (stopwatchTicks - _start - _pausedTicks) * 10_000_000 / Stopwatch.Frequency;

    public long NowHns => ToHns(_paused ? _pauseBegan : Stopwatch.GetTimestamp());
}

/// <summary>
/// Records the sound the PC is playing and/or a microphone, mixes both into one 48 kHz stereo stream and hands it out in
/// small chunks stamped on the recording clock. Each packet is placed by the time it was captured, so quiet stretches
/// (nothing playing) become silence and both sources stay in step with the video.
/// </summary>
internal sealed class AudioMixer : IDisposable
{
    public const int Rate = 48000, Channels = 2;
    const int RingFrames = Rate * 4;
    const long LagHns = 800_000; // 80 ms: wait this long before sealing a piece of audio, so late packets still land in it

    sealed class Source
    {
        public IAudioClient Client = null!;
        public IAudioCaptureClient Capture = null!;
        public volatile bool Muted;
        public long NextFrame = -1;
    }

    readonly RecordClock _clock;
    readonly bool _wantSystem, _wantMic;
    readonly string? _micId;
    Source? _system, _mic;
    Thread? _thread;
    volatile bool _stop;
    readonly int[] _ring = new int[RingFrames * Channels];
    long _emitted;

    /// <summary>Loudest sample written so far (0..32767); 0 means the recording is silent.</summary>
    public int Peak { get; private set; }

    /// <summary>Audio frames received from the devices and placed on the timeline (for diagnostics).</summary>
    public long PlacedFrames { get; private set; }

    public bool HasSystem => _system != null;
    public bool HasMic => _mic != null;
    public bool SystemMuted { get => _system?.Muted ?? false; set { if (_system != null) _system.Muted = value; } }
    public bool MicMuted { get => _mic?.Muted ?? false; set { if (_mic != null) _mic.Muted = value; } }

    /// <summary>pcm bytes, count, time and duration in 100 ns units.</summary>
    public event Action<byte[], int, long, long>? Chunk;
    public event Action<string>? Warning;

    public AudioMixer(RecordClock clock, bool system, bool mic, string? micId)
    {
        _clock = clock; _wantSystem = system; _wantMic = mic; _micId = micId;
    }

    readonly ManualResetEventSlim _begin = new();

    /// <summary>Lets the capture loop run. Call right after the recording clock has started.</summary>
    public void Begin() => _begin.Set();

    /// <summary>Opens the devices and starts the capture thread. Sources that can't be opened are skipped with a warning.</summary>
    public void Start()
    {
        using var ready = new ManualResetEventSlim();
        _thread = new Thread(() => Run(ready)) { IsBackground = true, Name = "SnapTool audio" };
        _thread.SetApartmentState(ApartmentState.MTA);
        _thread.Start();
        ready.Wait();
    }

    void Run(ManualResetEventSlim ready)
    {
        try
        {
            if (_wantSystem) _system = TryOpen(true, "System sound");
            if (_wantMic) _mic = TryOpen(false, "Microphone");
        }
        finally { ready.Set(); }
        if (_system == null && _mic == null) return;
        _begin.Wait(); // packets that arrive before the clock starts are dropped by Place (they belong to before time zero)

        var buffer = new byte[Rate * Channels * 2 / 4]; // up to 250 ms per chunk
        try
        {
            while (!_stop)
            {
                Drain(_system); Drain(_mic);
                Emit(buffer, false);
                Thread.Sleep(8);
            }
            Drain(_system); Drain(_mic);
            Emit(buffer, true);
        }
        catch (Exception ex)
        {
            Log.Write("Audio recording stopped: " + ex);
            Warning?.Invoke("Audio stopped: " + ex.Message);
        }
        foreach (var s in new[] { _system, _mic })
        {
            try { s?.Client.Stop(); } catch { }
        }
    }

    Source? TryOpen(bool loopback, string what)
    {
        try
        {
            var (client, capture) = AudioDevices.Open(loopback, _micId);
            client.Start();
            return new Source { Client = client, Capture = capture };
        }
        catch (Exception ex)
        {
            Log.Write($"{what} not available: {ex.Message}");
            Warning?.Invoke($"{what} isn't available – recording without it.");
            return null;
        }
    }

    void Drain(Source? src)
    {
        if (src == null) return;
        while (true)
        {
            src.Capture.GetNextPacketSize(out uint size);
            if (size == 0) break;
            src.Capture.GetBuffer(out var data, out uint frames, out uint flags, out _, out ulong qpc);
            try
            {
                if (!_clock.Paused && !src.Muted && (flags & 2) == 0) // 2 = silent packet
                    Place(src, data, (int)frames, qpc);
            }
            finally { src.Capture.ReleaseBuffer(frames); }
        }
    }

    void Place(Source src, IntPtr data, int frames, ulong qpc100ns)
    {
        // Where this packet belongs on the recording's timeline, in frames. Back-to-back packets are kept contiguous so
        // timestamp jitter doesn't leave clicks; a real gap or jump re-aligns.
        long ticks = (long)((double)qpc100ns * Stopwatch.Frequency / 10_000_000);
        long pos = _clock.ToHns(ticks) * Rate / 10_000_000;
        if (src.NextFrame >= 0 && Math.Abs(pos - src.NextFrame) < Rate / 25) pos = src.NextFrame;
        src.NextFrame = pos + frames;

        int skip = 0;
        if (pos < _emitted) skip = (int)Math.Min(frames, _emitted - pos); // too late: that part has already been written out
        if (pos + frames > _emitted + RingFrames) frames = (int)Math.Max(0, _emitted + RingFrames - pos);
        if (skip >= frames) return;
        PlacedFrames += frames - skip;

        var samples = new short[frames * Channels];
        Marshal.Copy(data, samples, 0, samples.Length);
        for (int i = skip; i < frames; i++)
        {
            int idx = (int)((pos + i) % RingFrames) * Channels;
            _ring[idx] += samples[i * Channels];
            _ring[idx + 1] += samples[i * Channels + 1];
        }
    }

    void Emit(byte[] buffer, bool final)
    {
        if (_clock.Paused && !final) return;
        long target = Math.Max(0, _clock.NowHns - (final ? 0 : LagHns)) * Rate / 10_000_000;
        int maxFrames = buffer.Length / (Channels * 2);
        while (_emitted < target)
        {
            int n = (int)Math.Min(maxFrames, target - _emitted);
            for (int i = 0; i < n; i++)
            {
                int idx = (int)((_emitted + i) % RingFrames) * Channels;
                for (int c = 0; c < Channels; c++)
                {
                    int v = Math.Clamp(_ring[idx + c], short.MinValue, short.MaxValue);
                    _ring[idx + c] = 0;
                    if (Math.Abs(v) > Peak) Peak = Math.Abs(v);
                    int o = (i * Channels + c) * 2;
                    buffer[o] = (byte)v;
                    buffer[o + 1] = (byte)(v >> 8);
                }
            }
            long time = _emitted * 10_000_000 / Rate;
            long dur = n * 10_000_000L / Rate;
            _emitted += n;
            Chunk?.Invoke(buffer, n * Channels * 2, time, dur);
        }
    }

    /// <summary>Stops capturing and writes out what's left. Returns once the last chunk has been delivered.</summary>
    public void Stop()
    {
        _stop = true;
        _begin.Set();
        _thread?.Join(5000);
    }

    public void Dispose() => Stop();
}
