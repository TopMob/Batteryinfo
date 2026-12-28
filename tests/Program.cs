global using System.IO;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using Volt;
using Volt.Core;
using Volt.UI;

internal static class Program
{
    [STAThread]
    public static void Main(string[] args)
    {
        System.Globalization.CultureInfo.CurrentCulture = System.Globalization.CultureInfo.GetCultureInfo("ru-RU");
        HistoryStoreTests.Run();
        SessionTests.Run();
        ExtremesTests.Run();
        AiTests.Run();
        SamplingTests.Run();
        CheckTimer();
        Console.WriteLine("Passed session, extrema, report, and recorder tests.");
        if (args.Contains("--hardware"))
        {
            var reading = BatteryReader.Read();
            BatteryReader.Invalidate();
            Console.WriteLine(reading);
            Console.WriteLine(BatteryReader.Read());
        }
        if (args.Contains("--visual")) Render();
    }

    private static void CheckTimer()
    {
        var entries = new List<Reading>();
        using var signal = new AutoResetEvent(false);
        int attempts = 0;
        using var recorder = new Recorder(r =>
        {
            if (++attempts == 2) throw new IOException("Test write failure");
            entries.Add(r);
        }, () => new Reading(DateTimeOffset.Now,PowerState.Discharging,44), TimeSpan.FromMilliseconds(90));
        recorder.Updated += (_,_) => signal.Set();
        void Wait() { if (!signal.WaitOne(3000)) throw new Exception("Recorder timeout"); }
        recorder.Start();
        Wait(); Wait(); Wait(); Wait();
        recorder.Suspend();
        if (entries.Count < 3 || !entries[0].BreakBefore || !entries[1].BreakBefore || entries[2].BreakBefore)
            throw new Exception("Failed recovery after write error");
        if (signal.WaitOne(200)) throw new Exception("Recorded while suspended");
        recorder.Start();
        Wait();
        recorder.Suspend();
        if (!entries[^1].BreakBefore) throw new Exception("Missed resume");
        recorder.Clear(entries.Clear);
        if (entries.Count != 0) throw new Exception("Clear");
    }

    private class TestApplication : App { protected override void OnStartup(StartupEventArgs e) { } }

    private static void Render()
    {

        var app = new TestApplication();
        app.Resources = new ResourceDictionary { Source = new Uri("/Volt;component/Theme.xaml", UriKind.Relative) };
        SynchronizationContext.SetSynchronizationContext(new DispatcherSynchronizationContext());
        var dir = Directory.CreateTempSubdirectory("Volt-ui-");
        try
        {
            using var store = new HistoryStore(Path.Combine(dir.FullName,"history.sqlite"));
            var now = DateTimeOffset.Now;
            var window = new MainWindow(app,store) { ShowInTaskbar = false, ShowActivated = false,
                WindowStartupLocation = WindowStartupLocation.Manual, Left = -4000, Top = 0 };
            new System.Windows.Interop.WindowInteropHelper(window).EnsureHandle();
            window.Show();
            Pump(250);
            Snap(window,"empty");
            for (int i = 0; i < 240; i++)
            {
                if (i is > 115 and < 130) continue;
                bool charge = i > 205 || i is > 110 and < 161;
                int percent = i switch { <=110 => 95 - i/2, <=160 => 40 + (i-110), <=205 => 90-(i-160), _ => 45+(i-205) };
                store.Add(new Reading(now.AddMinutes(i-239),charge ? PowerState.Charging : PowerState.Discharging,percent,
                    percent*516,51600,55000,charge ? 17400 : -12400,11730,56,31.8,charge,"Test Battery","Example","LION"));
            }
            window.Recorded(store.Page(0,1).Single(),null);
            Pump(200);
            var beforePreview = window.Host.Content;
            var preview = store.Page(0,1).Single() with { RateMW = 11800 };
            window.ShowPreview(preview);
            Pump(100);
            if (!ReferenceEquals(beforePreview, window.Host.Content) || store.Page(0,1).Single().RateMW == 11800)
                throw new Exception("Preview replaced history or rewrote the screen");
            Snap(window,"overview");
            window.Nav2.IsChecked = true;
            Pump(180); Snap(window,"health");
            window.Nav1.IsChecked = true;
            Pump(180); Snap(window,"sessions");
            window.Nav3.IsChecked = true;
            Pump(180); Snap(window,"log");
            window.Nav4.IsChecked = true;
            Pump(100); Snap(window,"settings");
            window.Width = window.MinWidth; window.Height = 640;
            window.Nav0.IsChecked = true;
            Pump(200); Snap(window,"compact");
            var export = new ExportWindow(store) { Owner = window, ShowActivated = false };
            export.Show();
            Pump(350); Snap(export,"export");
            export.Custom.IsChecked = true;
            Pump(350); Snap(export,"period");
            export.FromTime.Text = "29:00";
            Pump(190);
            if (export.Save.IsEnabled) throw new Exception("Invalid time");
            export.FromTime.Text = "00:00";
            export.All.IsChecked = true;
            Pump(300);
            if (!export.Save.IsEnabled) throw new Exception("Valid selection disabled");
            export.Close();
            window.Hide();
            Console.WriteLine("WPF views rendered successfully.");
        }
        finally { dir.Delete(true); }
    }

    private static void Pump(int milliseconds)
    {
        var frame = new DispatcherFrame();
        var timer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(milliseconds) };
        timer.Tick += (_,_) => { timer.Stop(); frame.Continue = false; };
        timer.Start();
        Dispatcher.PushFrame(frame);
    }

    private static void Snap(Window window, string name)
    {
        if (window is MainWindow m && m.Warning.IsVisible) throw new Exception(m.WarningText.Text);
        var visual = (FrameworkElement)window.Content;
        var dpi = VisualTreeHelper.GetDpi(visual);
        double scale = dpi.DpiScaleX;
        var bmp = new RenderTargetBitmap((int)(visual.ActualWidth*scale),(int)(visual.ActualHeight*scale),96*scale,96*scale,PixelFormats.Pbgra32);
        bmp.Render(visual);
        Directory.CreateDirectory("work/screens");
        using var stream = File.Create($"work/screens/{name}.png");
        var png = new PngBitmapEncoder();
        png.Frames.Add(BitmapFrame.Create(bmp));
        png.Save(stream);
    }
}
