using Microsoft.Win32;
using System.Globalization;
using System.Windows;
using Forms = System.Windows.Forms;
using Volt.Core;

namespace Volt;

public partial class App : Application
{
    internal static readonly string Folder = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "VoltBattery");
    internal static string Database => Path.Combine(Folder, "history.sqlite3");
    internal HistoryStore Store { get; private set; } = null!;
    internal Recorder Recorder { get; private set; } = null!;
    private Forms.NotifyIcon? tray;
    private Mutex? mutex;
    private EventWaitHandle? activate;
    private RegisteredWaitHandle? listener;
    private MainWindow? shell;
    private Reading? lastReading;
    private Reading? preview;
    private Exception? lastError;
    private string? startupWarning;
    private DeviceNotifications? devices;
    private bool notified;
    internal bool IsExiting { get; private set; }
    internal void Quit() { IsExiting = true; Shutdown(); }

    protected override void OnStartup(StartupEventArgs e)
    {
        base.OnStartup(e);
        CultureInfo.DefaultThreadCurrentCulture = CultureInfo.GetCultureInfo("ru-RU");
        try
        {
            string key = @"Local\VoltBattery." + System.Security.Principal.WindowsIdentity.GetCurrent().User!.Value;
            mutex = new Mutex(false, key, out bool first);
            activate = new EventWaitHandle(false, EventResetMode.AutoReset, key + ".Show");
            if (!first)
            {
                if (!e.Args.Contains("--tray")) activate.Set();
                Shutdown();
                return;
            }

            Store = new HistoryStore(Database);
            Recorder = new Recorder(Store.Add);
            devices = new DeviceNotifications(Recorder.PowerChanged);
            listener = ThreadPool.RegisterWaitForSingleObject(activate,
                (_, _) => Dispatcher.BeginInvoke(Restore), null, Timeout.Infinite, false);
            var menu = new Forms.ContextMenuStrip
            {
                Renderer = new UI.TrayRenderer(),
                BackColor = System.Drawing.Color.FromArgb(27,25,41),
                ForeColor = System.Drawing.Color.FromArgb(243,240,254),
                ShowImageMargin = false,
                Padding = new Forms.Padding(3,5,3,5)
            };
            menu.Items.Add("Открыть Volt", null, (_, _) => Restore());
            menu.Items.Add("Отчёт для ИИ…", null, (_, _) => { Restore(); shell?.ShowExport(); });
            menu.Items.Add(new Forms.ToolStripSeparator());
            menu.Items.Add("Завершить работу", null, (_, _) => { if (shell?.Exporting != true) Quit(); else Restore(); });
            tray = new Forms.NotifyIcon
            {
                Icon = new System.Drawing.Icon(GetResourceStream(new Uri("Volt.ico", UriKind.Relative)).Stream, 32, 32),
                Text = "Volt   Получение данных…",
                ContextMenuStrip = menu,
                Visible = true
            };
            tray.MouseClick += (_, args) => { if (args.Button == Forms.MouseButtons.Left) Restore(); };
            Recorder.Preview += r => Dispatcher.BeginInvoke(() =>
            {
                if (tray == null) return;
                preview = r;
                UpdateTray(r, null);
                shell?.ShowPreview(r);
            });
            Recorder.Updated += (r, error) => Dispatcher.BeginInvoke(() =>
            {
                if (tray == null) return;
                UpdateTray(r, error);
                preview = null;
                lastReading = r;
                lastError = error;
                shell?.Recorded(r, error);
            });
            SystemEvents.PowerModeChanged += PowerChanged;
            Recorder.Start();

            try { if (!e.Args.Contains("--no-register")) Volt.Startup.EnsureRegistered(); }
            catch (Exception ex) { startupWarning = "Не удалось включить автозапуск. " + ex.Message; }
            if (!e.Args.Contains("--tray")) Restore();
        }
        catch (Exception ex)
        {
            if (e.Args.Contains("--diagnostic")) Console.Error.WriteLine(ex);
            else MessageBox.Show("Не удалось запустить Volt.\n\n" + ex.Message, "Volt", MessageBoxButton.OK, MessageBoxImage.Error);
            Shutdown(1);
        }
    }

    private void UpdateTray(Reading? reading, Exception? error)
    {
        string text = error != null ? "Volt  Ошибка записи" :
            $"Volt  {UI.Fmt.Percent(reading?.Percent)}  {UI.Fmt.State(reading!.State)}";
        if (tray != null && tray.Text != text) tray.Text = text;
    }

    private sealed class DeviceNotifications : Forms.NativeWindow
    {
        private readonly Action changed;
        public DeviceNotifications(Action changed)
        {
            this.changed = changed;
            CreateHandle(new Forms.CreateParams());
        }
        protected override void WndProc(ref Forms.Message m)
        {
            // WM_DEVICECHANGE broadcasts include dock and battery hot swaps.
            if (m.Msg == 0x219 && m.WParam is 7 or 0x8000 or 0x8004)
            {
                BatteryReader.Invalidate();
                changed();
            }
            base.WndProc(ref m);
        }
    }

    private void PowerChanged(object sender, PowerModeChangedEventArgs e)
    {
        if (e.Mode == PowerModes.Suspend) Recorder.Suspend();
        if (e.Mode == PowerModes.StatusChange) Recorder.PowerChanged();
        if (e.Mode == PowerModes.Resume)
        {
            BatteryReader.Invalidate();
            Recorder.Start();
        }
    }

    internal void Restore()
    {
        if (IsExiting) return;
        // A login launch records without allocating the dashboard, charts or GPU surface.
        if (shell == null)
        {
            shell = new MainWindow(this);
            MainWindow = shell;
            if (lastReading != null || lastError != null) shell.Recorded(lastReading,lastError);
            if (preview != null) shell.ShowPreview(preview);
            if (startupWarning != null) shell.Warn(startupWarning);
        }
        if (!shell.IsVisible) shell.Show();
        if (shell.WindowState == WindowState.Minimized) shell.WindowState = WindowState.Normal;
        shell.Activate();
        if (shell.OwnedWindows.Count > 0) shell.OwnedWindows[0].Activate();
    }

    internal void ToTray()
    {
        shell?.Hide();
        if (!notified && tray is not null)
        {
            tray.ShowBalloonTip(2500, "Volt работает в трее", "Запись продолжается каждую минуту. Для выхода откройте меню значка.", Forms.ToolTipIcon.Info);
            notified = true;
        }
    }

    protected override void OnExit(ExitEventArgs e)
    {
        SystemEvents.PowerModeChanged -= PowerChanged;
        listener?.Unregister(null);
        activate?.Dispose();
        if (tray is not null)
        {
            tray.Visible = false;
            tray.ContextMenuStrip?.Dispose();
            tray.Icon?.Dispose();
            tray.Dispose();
            tray = null;
        }
        devices?.DestroyHandle();
        Recorder?.Dispose();
        Store?.Dispose();
        mutex?.Dispose();
        base.OnExit(e);
    }
}

internal static class Startup
{
    private const string Run = @"Software\Microsoft\Windows\CurrentVersion\Run";
    private const string Name = "VoltBattery";
    private const string Preferences = @"Software\VoltBattery";
    private static string Command => $"\"{Environment.ProcessPath}\" --tray";

    public static bool Enabled
    {
        get
        {
            using var run = Registry.CurrentUser.OpenSubKey(Run);
            return run?.GetValue(Name) as string == Command;
        }
        set
        {
            using var run = Registry.CurrentUser.CreateSubKey(Run);
            if (value) run.SetValue(Name, Command);
            else run.DeleteValue(Name, false);
            using var settings = Registry.CurrentUser.CreateSubKey(Preferences);
            settings.SetValue("LaunchAtLogin", value ? 1 : 0, RegistryValueKind.DWord);
        }
    }

    public static void EnsureRegistered()
    {
        // Only register the packaged executable, never dotnet.exe or a test host.
        if (!string.Equals(Path.GetFileName(Environment.ProcessPath), "Volt.exe", StringComparison.OrdinalIgnoreCase)) return;
        using var settings = Registry.CurrentUser.OpenSubKey(Preferences);
        if (settings?.GetValue("LaunchAtLogin") is not 0 && !Enabled) Enabled = true;
    }
}
