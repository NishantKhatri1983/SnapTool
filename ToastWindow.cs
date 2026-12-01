using System;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Threading;

namespace SnapTool;

/// <summary>
/// The "Copied and saved" toast. Unlike a Windows balloon it never queues: there is one window, a new capture
/// updates it in place (with a running count), it never takes focus, it sits above the taskbar instead of over the
/// tray icon, and it goes away by itself after a moment. Click = open the capture, right-click = dismiss.
/// </summary>
internal sealed class ToastWindow : Window
{
    const double EdgeGap = 14;
    static readonly TimeSpan Life = TimeSpan.FromMilliseconds(1800);
    static readonly TimeSpan HoverLife = TimeSpan.FromMilliseconds(1200);

    static ToastWindow? _instance;

    readonly TextBlock _title = new() { FontSize = 13, FontWeight = FontWeights.SemiBold, Foreground = Brushes.White };
    readonly TextBlock _detail = new()
    {
        FontSize = 11.5, Foreground = new SolidColorBrush(Color.FromRgb(0xC8, 0xC8, 0xC8)),
        TextTrimming = TextTrimming.CharacterEllipsis, Margin = new Thickness(0, 2, 0, 0),
    };
    readonly DispatcherTimer _timer = new();
    Action? _onClick;
    int _count;

    ToastWindow()
    {
        WindowStyle = WindowStyle.None;
        AllowsTransparency = true;
        Background = Brushes.Transparent;
        ShowInTaskbar = false;
        ShowActivated = false;
        Topmost = true;
        ResizeMode = ResizeMode.NoResize;
        SizeToContent = SizeToContent.WidthAndHeight;
        Focusable = false;

        var stack = new StackPanel { MinWidth = 230, MaxWidth = 340 };
        stack.Children.Add(_title);
        stack.Children.Add(_detail);
        Content = new Border
        {
            Child = stack,
            Background = new SolidColorBrush(Color.FromRgb(0x26, 0x26, 0x2B)),
            BorderBrush = new SolidColorBrush(Color.FromRgb(0x4A, 0x4A, 0x52)),
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(8),
            Padding = new Thickness(14, 10, 14, 11),
            Cursor = Cursors.Hand,
            Effect = null,
        };

        _timer.Tick += (_, _) => Dismiss();
        MouseEnter += (_, _) => _timer.Stop();
        MouseLeave += (_, _) => { _timer.Interval = HoverLife; _timer.Start(); };
        MouseLeftButtonUp += (_, _) => { var act = _onClick; Dismiss(); act?.Invoke(); };
        MouseRightButtonUp += (_, _) => Dismiss();
        SourceInitialized += (_, _) =>
        {
            // Tool window that never becomes the foreground window, so it can't steal focus from what's being captured.
            var h = new WindowInteropHelper(this).Handle;
            SetWindowLong(h, GWL_EXSTYLE, GetWindowLong(h, GWL_EXSTYLE) | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW);
        };
    }

    /// <summary>Shows the toast, or updates it in place if it's already up.</summary>
    public static void Notify(string title, string detail, Action? onClick)
    {
        var t = _instance ??= new ToastWindow();
        t.Present(title, detail, onClick);
    }

    /// <summary>While a screen recording runs, toasts are kept out of the video (excluded from capture).</summary>
    public static bool HideFromCapture { get; set; }

    internal static ToastWindow? Current => _instance;
    internal string TitleText => _title.Text;

    /// <summary>Hides any toast that's up (used when exiting).</summary>
    public static void CloseAll()
    {
        var t = _instance;
        _instance = null;
        try { t?.Close(); } catch { }
    }

    void Present(string title, string detail, Action? onClick)
    {
        _count = IsVisible ? _count + 1 : 1;
        _onClick = onClick;
        _title.Text = _count > 1 ? $"{title}  ×{_count}" : title;
        _detail.Text = detail;

        UpdateLayout();
        Place();
        if (!IsVisible)
        {
            Opacity = 0;
            Show();
            Place();
            BeginAnimation(OpacityProperty, new DoubleAnimation(1, TimeSpan.FromMilliseconds(110)));
        }
        else
        {
            BeginAnimation(OpacityProperty, null);
            Opacity = 1;
        }
        _timer.Stop();
        _timer.Interval = Life;
        _timer.Start();
        var handle = new WindowInteropHelper(this).Handle;
        if (handle != IntPtr.Zero) Native.SetWindowDisplayAffinity(handle, HideFromCapture ? Native.WDA_EXCLUDEFROMCAPTURE : 0);
    }

    void Place()
    {
        var area = SystemParameters.WorkArea; // excludes the taskbar, so the tray icon stays uncovered
        double w = ActualWidth > 0 ? ActualWidth : Width, h = ActualHeight > 0 ? ActualHeight : Height;
        if (double.IsNaN(w)) w = 260;
        if (double.IsNaN(h)) h = 56;
        Left = area.Right - w - EdgeGap;
        Top = area.Bottom - h - EdgeGap;
    }

    void Dismiss()
    {
        _timer.Stop();
        _count = 0;
        _onClick = null;
        if (!IsVisible) return;
        var fade = new DoubleAnimation(0, TimeSpan.FromMilliseconds(140));
        fade.Completed += (_, _) => { if (_count == 0) Hide(); };
        BeginAnimation(OpacityProperty, fade);
    }

    const int GWL_EXSTYLE = -20;
    const int WS_EX_NOACTIVATE = 0x08000000, WS_EX_TOOLWINDOW = 0x00000080;
    [DllImport("user32.dll")] static extern int GetWindowLong(IntPtr hWnd, int nIndex);
    [DllImport("user32.dll")] static extern int SetWindowLong(IntPtr hWnd, int nIndex, int dwNewLong);
}
