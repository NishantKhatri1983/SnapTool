using System;
using System.Runtime.InteropServices;

namespace SnapTool.Recording;

// ---- Windows Media Foundation, just the few calls an MP4 writer needs (no packages: it ships with Windows) ----

[ComImport, Guid("2CD2D921-C447-44A7-A13C-4ADABFC247E3"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
internal interface IMFAttributes
{
    // Only SetUINT32 / SetUINT64 / SetGUID are called; the rest keep the 30 slots in the right order.
    void GetItem(); void GetItemType(); void CompareItem(); void Compare(); void GetUINT32(); void GetUINT64(); void GetDouble();
    void GetGUID(); void GetStringLength(); void GetString(); void GetAllocatedString(); void GetBlobSize(); void GetBlob();
    void GetAllocatedBlob(); void GetUnknown(); void SetItem(); void DeleteItem(); void DeleteAllItems();
    void SetUINT32(ref Guid key, int value);
    void SetUINT64(ref Guid key, long value);
    void SetDouble();
    void SetGUID(ref Guid key, ref Guid value);
    void SetString(); void SetBlob(); void SetUnknown(); void LockStore(); void UnlockStore(); void GetCount();
    void GetItemByIndex(); void CopyAllItems();
}

[ComImport, Guid("C40A00F2-B93A-4D80-AE8C-5A1C634F58E4"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
internal interface IMFSample
{
    // IMFAttributes (30 slots) comes first in the table.
    void A00(); void A01(); void A02(); void A03(); void A04(); void A05(); void A06(); void A07(); void A08(); void A09();
    void A10(); void A11(); void A12(); void A13(); void A14(); void A15(); void A16(); void A17(); void A18(); void A19();
    void A20(); void A21(); void A22(); void A23(); void A24(); void A25(); void A26(); void A27(); void A28(); void A29();
    void GetSampleFlags(); void SetSampleFlags(); void GetSampleTime();
    void SetSampleTime(long hns);
    void GetSampleDuration();
    void SetSampleDuration(long hns);
    void GetBufferCount(); void GetBufferByIndex(); void ConvertToContiguousBuffer();
    void AddBuffer(IMFMediaBuffer buffer);
}

[ComImport, Guid("045FA593-8799-42B8-BC8D-8968C6453507"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
internal interface IMFMediaBuffer
{
    void Lock(out IntPtr buffer, out int maxLength, out int currentLength);
    void Unlock();
    void GetCurrentLength(out int length);
    void SetCurrentLength(int length);
    void GetMaxLength(out int length);
}

[ComImport, Guid("3137F1CD-FE5E-4805-A5D8-FB477448CB3D"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
internal interface IMFSinkWriter
{
    void AddStream(IMFAttributes targetMediaType, out int streamIndex);
    void SetInputMediaType(int streamIndex, IMFAttributes inputMediaType, IMFAttributes? encodingParameters);
    void BeginWriting();
    void WriteSample(int streamIndex, IMFSample sample);
    void SendStreamTick(); void PlaceMarker(); void NotifyEndOfSegment(); void Flush();
    void DoFinalize();
    void GetServiceForStream(); void GetStatistics();
}

internal static class Mf
{
    public const uint Version = 0x00020070; // MF_SDK_VERSION 2, MF_API_VERSION 0x70

    [DllImport("mfplat.dll")] public static extern int MFStartup(uint version, uint flags);
    [DllImport("mfplat.dll")] public static extern int MFShutdown();
    [DllImport("mfplat.dll")] public static extern int MFCreateMediaType(out IMFAttributes type);
    [DllImport("mfplat.dll")] public static extern int MFCreateAttributes(out IMFAttributes attributes, int size);
    [DllImport("mfplat.dll")] public static extern int MFCreateSample(out IMFSample sample);
    [DllImport("mfplat.dll")] public static extern int MFCreateMemoryBuffer(int maxLength, out IMFMediaBuffer buffer);
    [DllImport("mfreadwrite.dll", CharSet = CharSet.Unicode)]
    public static extern int MFCreateSinkWriterFromURL(string url, IntPtr byteStream, IMFAttributes? attributes, out IMFSinkWriter writer);

    // attribute keys
    public static Guid MajorType = new("48eba18e-f8c9-4687-bf11-0a74c9f96a8f");
    public static Guid SubType = new("f7e34c9a-42e8-4714-b74b-cb29d72c35e5");
    public static Guid AvgBitrate = new("20332624-fb0d-4d9e-bd0d-cbf6786c102e");
    public static Guid InterlaceMode = new("e2724bb8-e676-4806-b4b2-a8d6efb44ccd");
    public static Guid FrameSize = new("1652c33d-d6b2-4012-b834-72030849a37d");
    public static Guid FrameRate = new("c459a2e8-3d2c-4e44-b132-fee5156c7bb0");
    public static Guid PixelAspect = new("c6376a1e-8d0a-4027-be45-6d9a0ad39bb6");
    public static Guid DefaultStride = new("644b4e48-1e02-4516-b0eb-c01ca9d49ac6");
    public static Guid AllSamplesIndependent = new("c9173739-5e56-461c-b713-46fb995cb95f");
    public static Guid Mpeg2Profile = new("ad76a80b-2d5c-4e0b-b375-64e520137036");
    public static Guid AudioChannels = new("37e48bf5-645e-4c5b-89de-ada9e29b696a");
    public static Guid AudioSamplesPerSecond = new("5faeeae7-0290-4c31-9e8a-c534f68d9dba");
    public static Guid AudioBitsPerSample = new("f2deb57f-40fa-4764-aa33-ed4f2d1ff669");
    public static Guid AudioBlockAlignment = new("322de230-9eeb-43bd-ab7a-ff412251541d");
    public static Guid AudioAvgBytesPerSecond = new("1aab75c8-cfef-451c-ab95-ac034b8e1731");
    public static Guid AacPayloadType = new("bfbabe79-7434-4d1c-94f0-72a3b9e17188");
    public static Guid AacProfileLevel = new("7632f0e6-9538-4d61-acda-ea29c8c14456");
    public static Guid EnableHardwareTransforms = new("a634a91c-822b-41b9-a494-4de4643612b0");

    // media types
    public static Guid Video = new("73646976-0000-0010-8000-00AA00389B71");
    public static Guid Audio = new("73647561-0000-0010-8000-00AA00389B71");
    public static Guid H264 = new("34363248-0000-0010-8000-00AA00389B71");
    public static Guid Rgb32 = new("00000016-0000-0010-8000-00AA00389B71");
    public static Guid Aac = new("00001610-0000-0010-8000-00AA00389B71");
    public static Guid Pcm = new("00000001-0000-0010-8000-00AA00389B71");
}

/// <summary>
/// Writes an MP4 (H.264 video, optional AAC audio) through Media Foundation's sink writer. Frames go in as plain BGRA
/// pixels and 48 kHz stereo 16-bit PCM; Windows converts and encodes them (on the GPU when it can).
/// Video and audio may be written from different threads.
/// </summary>
internal sealed class Mp4Writer : IDisposable
{
    readonly IMFSinkWriter _writer;
    readonly int _videoStream, _audioStream = -1;
    readonly int _frameBytes;
    readonly object _lock = new();
    bool _finished, _started;

    public bool Hardware { get; }

    public Mp4Writer(string path, int width, int height, int fps, int bitrate, bool withAudio, bool hardware)
    {
        Hardware = hardware;
        _frameBytes = width * height * 4;
        Check(Mf.MFStartup(Mf.Version, 0));
        _started = true;
        try
        {
            Check(Mf.MFCreateAttributes(out var attrs, 1));
            attrs.SetUINT32(ref Mf.EnableHardwareTransforms, hardware ? 1 : 0);
            Check(Mf.MFCreateSinkWriterFromURL(path, IntPtr.Zero, attrs, out _writer));
            Marshal.ReleaseComObject(attrs);

            // Video: what goes into the file ...
            Check(Mf.MFCreateMediaType(out var vOut));
            Set(vOut, ref Mf.MajorType, Mf.Video);
            Set(vOut, ref Mf.SubType, Mf.H264);
            vOut.SetUINT32(ref Mf.AvgBitrate, bitrate);
            vOut.SetUINT32(ref Mf.InterlaceMode, 2); // progressive
            vOut.SetUINT32(ref Mf.Mpeg2Profile, 77); // H.264 Main
            vOut.SetUINT64(ref Mf.FrameSize, Pack(width, height));
            vOut.SetUINT64(ref Mf.FrameRate, Pack(fps, 1));
            vOut.SetUINT64(ref Mf.PixelAspect, Pack(1, 1));
            _writer.AddStream(vOut, out _videoStream);
            Marshal.ReleaseComObject(vOut);

            // ... and what we hand in: top-down 32-bit pixels.
            Check(Mf.MFCreateMediaType(out var vIn));
            Set(vIn, ref Mf.MajorType, Mf.Video);
            Set(vIn, ref Mf.SubType, Mf.Rgb32);
            vIn.SetUINT32(ref Mf.InterlaceMode, 2);
            vIn.SetUINT32(ref Mf.DefaultStride, width * 4);
            vIn.SetUINT64(ref Mf.FrameSize, Pack(width, height));
            vIn.SetUINT64(ref Mf.FrameRate, Pack(fps, 1));
            vIn.SetUINT64(ref Mf.PixelAspect, Pack(1, 1));
            vIn.SetUINT32(ref Mf.AllSamplesIndependent, 1);
            _writer.SetInputMediaType(_videoStream, vIn, null);
            Marshal.ReleaseComObject(vIn);

            if (withAudio)
            {
                Check(Mf.MFCreateMediaType(out var aOut));
                Set(aOut, ref Mf.MajorType, Mf.Audio);
                Set(aOut, ref Mf.SubType, Mf.Aac);
                aOut.SetUINT32(ref Mf.AudioBitsPerSample, 16);
                aOut.SetUINT32(ref Mf.AudioSamplesPerSecond, AudioMixer.Rate);
                aOut.SetUINT32(ref Mf.AudioChannels, AudioMixer.Channels);
                aOut.SetUINT32(ref Mf.AudioAvgBytesPerSecond, 20000); // 160 kbit/s
                aOut.SetUINT32(ref Mf.AacPayloadType, 0);
                aOut.SetUINT32(ref Mf.AacProfileLevel, 0x29);
                _writer.AddStream(aOut, out _audioStream);
                Marshal.ReleaseComObject(aOut);

                Check(Mf.MFCreateMediaType(out var aIn));
                Set(aIn, ref Mf.MajorType, Mf.Audio);
                Set(aIn, ref Mf.SubType, Mf.Pcm);
                aIn.SetUINT32(ref Mf.AudioBitsPerSample, 16);
                aIn.SetUINT32(ref Mf.AudioSamplesPerSecond, AudioMixer.Rate);
                aIn.SetUINT32(ref Mf.AudioChannels, AudioMixer.Channels);
                aIn.SetUINT32(ref Mf.AudioBlockAlignment, AudioMixer.Channels * 2);
                aIn.SetUINT32(ref Mf.AudioAvgBytesPerSecond, AudioMixer.Rate * AudioMixer.Channels * 2);
                _writer.SetInputMediaType(_audioStream, aIn, null);
                Marshal.ReleaseComObject(aIn);
            }
            _writer.BeginWriting();
        }
        catch
        {
            if (_started) { Mf.MFShutdown(); _started = false; }
            throw;
        }
    }

    static long Pack(int hi, int lo) => ((long)hi << 32) | (uint)lo;

    static void Set(IMFAttributes a, ref Guid key, Guid value) => a.SetGUID(ref key, ref value);

    static void Check(int hr) { if (hr < 0) Marshal.ThrowExceptionForHR(hr); }

    /// <summary>One screen frame (BGRA, top-down, width*height*4 bytes). Times are in 100 ns units.</summary>
    public void WriteVideo(byte[] bgra, long timeHns, long durationHns) => Write(_videoStream, bgra, _frameBytes, timeHns, durationHns);

    /// <summary>One screen frame, filled in place by <paramref name="fill"/> (given the address of width*height*4 bytes): one copy fewer.</summary>
    public void WriteVideo(Action<IntPtr> fill, long timeHns, long durationHns)
    {
        Check(Mf.MFCreateMemoryBuffer(_frameBytes, out var buffer));
        IMFSample? sample = null;
        try
        {
            buffer.Lock(out var ptr, out _, out _);
            try { fill(ptr); } finally { buffer.Unlock(); }
            buffer.SetCurrentLength(_frameBytes);
            Check(Mf.MFCreateSample(out sample));
            sample.AddBuffer(buffer);
            sample.SetSampleTime(timeHns);
            sample.SetSampleDuration(durationHns);
            lock (_lock)
            {
                if (!_finished) _writer.WriteSample(_videoStream, sample);
            }
        }
        finally
        {
            if (sample != null) Marshal.ReleaseComObject(sample);
            Marshal.ReleaseComObject(buffer);
        }
    }

    /// <summary>A chunk of 48 kHz stereo 16-bit PCM.</summary>
    public void WriteAudio(byte[] pcm, int count, long timeHns, long durationHns)
    {
        if (_audioStream >= 0) Write(_audioStream, pcm, count, timeHns, durationHns);
    }

    void Write(int stream, byte[] data, int length, long time, long duration)
    {
        Check(Mf.MFCreateMemoryBuffer(length, out var buffer));
        IMFSample? sample = null;
        try
        {
            buffer.Lock(out var ptr, out _, out _);
            Marshal.Copy(data, 0, ptr, length);
            buffer.Unlock();
            buffer.SetCurrentLength(length);
            Check(Mf.MFCreateSample(out sample));
            sample.AddBuffer(buffer);
            sample.SetSampleTime(time);
            sample.SetSampleDuration(duration);
            lock (_lock)
            {
                if (!_finished) _writer.WriteSample(stream, sample);
            }
        }
        finally
        {
            if (sample != null) Marshal.ReleaseComObject(sample);
            Marshal.ReleaseComObject(buffer);
        }
    }

    /// <summary>Writes the end of the file. Call after the last sample, from one thread.</summary>
    public void Finish()
    {
        lock (_lock)
        {
            if (_finished) return;
            _finished = true;
            _writer.DoFinalize();
        }
    }

    public void Dispose()
    {
        try { Finish(); } catch { /* already failed */ }
        try { Marshal.ReleaseComObject(_writer); } catch { }
        if (_started) { _started = false; Mf.MFShutdown(); }
    }
}
