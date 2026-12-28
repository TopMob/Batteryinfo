using System.ComponentModel;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using Volt.Core;
using Volt.UI;
using static Volt.UI.Elements;

namespace Volt;

public partial class MainWindow : Window
{
    private readonly App app;
    private readonly HistoryStore store;
    private Reading? latest;
    private Reading? live;
    private List<Reading>? recentRows;
    private ContentControl? overviewHeader;
    private Session? currentSession;
    private (BatteryKey Key, Extremes Values)? historyStats;
    private int page, request, graphRange, sessionRange = 1, sessionType, sessionPage, logPage;
    private DateTime? logDate;
    private bool recordingError;
    private static readonly string[] Titles = ["Аккумулятор", "Сеансы", "Здоровье батареи", "Журнал измерений", "Настройки"];
    internal bool Exporting => OwnedWindows.OfType<ExportWindow>().Any(w => w.IsWriting);

    internal MainWindow(App application, HistoryStore? history = null)
    {
        app = application;
        store = history ?? app.Store;
        InitializeComponent();
        Width = Math.Min(Width, SystemParameters.WorkArea.Width - 28);
        Height = Math.Min(Height, SystemParameters.WorkArea.Height - 28);
        IsVisibleChanged += (_,_) =>
        {
            if (IsVisible) RefreshView();
            else
            {
                request++;
                Host.Content = null;
                overviewHeader = null;
                recentRows = null;
            }
        };
        StateChanged += (_,_) =>
        {
            if (WindowState == WindowState.Minimized) { app.ToTray(); return; }
            bool max = WindowState == WindowState.Maximized;
            Frame.Margin = new Thickness(max ? 7 : 0);
            MaximizeButton.Content = max ? "\uE923" : "\uE922";
            MaximizeButton.ToolTip = max ? "Восстановить" : "Развернуть";
        };
        PreviewKeyDown += (_, e) =>
        {
            if (e.Key == Key.E && e.KeyboardDevice.Modifiers == ModifierKeys.Control)
            { e.Handled = true; ShowExport(); }
        };
        Nav0.IsChecked = true;
    }

    protected override void OnClosing(CancelEventArgs e)
    {
        base.OnClosing(e);
        if (app.IsExiting || app.Dispatcher.HasShutdownStarted) return;
        e.Cancel = true;
        app.ToTray();
    }

    private void HideWindow(object sender, RoutedEventArgs e) => app.ToTray();
    private void Minimize(object sender, RoutedEventArgs e) => app.ToTray();
    private void Maximize(object sender, RoutedEventArgs e) =>
        WindowState = WindowState == WindowState.Maximized ? WindowState.Normal : WindowState.Maximized;
    private void ExportClick(object sender, RoutedEventArgs e) => ShowExport();
    internal void ShowExport()
    {
        if (OwnedWindows.OfType<ExportWindow>().FirstOrDefault() is { } existing) { existing.Activate(); return; }
        new ExportWindow(store) { Owner = this }.ShowDialog();
    }

    internal void Warn(string message)
    {
        WarningText.Text = message;
        Warning.Visibility = Visibility.Visible;
    }
    private void DismissWarning(object sender, RoutedEventArgs e) => Warning.Visibility = Visibility.Collapsed;

    internal void ShowPreview(Reading reading)
    {
        live = reading;
        if (IsVisible && page == 0 && overviewHeader != null)
            overviewHeader.Content = LiveMetrics(reading);
    }

    internal void Recorded(Reading? reading, Exception? error)
    {
        if (recordingError && error is null) Warning.Visibility = Visibility.Collapsed;
        recordingError = error != null;
        Recording.Text = error is null ? "Запись" : "Ошибка";
        Led.Fill = Paint(error is null ? "#4BDFB6" : "#FF96A9");
        if (error != null)
        {
            Warn("Ошибка записи. Повтор через 15 секунд. " + error.Message);
            return;
        }
        latest = live = reading;
        if (recentRows != null && reading != null)
        {
            if (recentRows.Count == 0 || reading.BreakBefore ||
                (reading.Time - recentRows[^1].Time).TotalSeconds is <= 0 or > 90) recentRows = null;
            else
            {
                recentRows.Add(reading);
                recentRows.RemoveAll(x => x.Time < reading.Time.AddDays(-7));
            }
        }
        if (historyStats is { } stats && stats.Key == BatteryKey.Of(reading!)) stats.Values.Add(reading!);
        else historyStats = null;

        Recording.ToolTip = $"Последняя запись в {reading!.Time.LocalDateTime:HH:mm:ss}";
        if (IsVisible && page != 4 && !(page == 3 && (logPage != 0 || logDate != null))) RefreshView();
    }

    private void Navigate(object sender, RoutedEventArgs e)
    {
        page = int.Parse((string)((RadioButton)sender).Tag);
        overviewHeader = null;
        recentRows = null;
        TitleText.Text = Titles[page];
        Subtitle.Text = "";
        DeviceLine.Visibility = Visibility.Collapsed;
        Scroll.ScrollToTop();
        Host.Content = null;
        if (IsVisible) RefreshView();
    }

    private void CaptionText(string value)
    {
        Subtitle.Text = value;
        Subtitle.ToolTip = value;
        DeviceLine.Visibility = value.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
    }

    private async void RefreshView()
    {
        int id = ++request;
        try
        {
            var now = DateTimeOffset.Now;
            var r = latest ?? new Reading(now, PowerState.Unknown);

            if (Host.Content == null) Host.Content = Label("Загрузка данных…", 14, Muted);
            if (page == 0)
            {
                var since = now.AddDays(-7);
                var rows = recentRows ?? await Task.Run(() => store.Load(since, now.AddTicks(1)));
                if (id != request) return;
                recentRows = rows;
                CaptionText(r.Device ?? (latest == null ? "" : "Данные Windows"));
                Host.Content = Overview(live ?? r,rows,now);
            }
            else if (page == 1)
            {
                var since = sessionRange switch { 0 => now.AddDays(-1), 1 => now.AddDays(-7), 2 => now.AddDays(-30), _ => (DateTimeOffset?)null };
                var sessions = await Task.Run(() => Sessions.Analyze(store.Stream(since,now.AddTicks(1))));
                if (id != request) return;
                CaptionText("Время по сохранённым замерам");
                Host.Content = SessionList(sessions);
            }
            else if (page == 2)
            {
                var key = BatteryKey.Of(r);
                var cached = historyStats is { } previous && previous.Key == key ? previous.Values : null;
                var (records, days) = await Task.Run(() => (cached ?? Extremes.Analyze(store.Stream(),r), store.DailyCapacity(r)));
                if (id != request) return;
                historyStats = (key, records);
                CaptionText(r.Device ?? "");
                Host.Content = Health(r,records,days,now);
            }
            else if (page == 3)
            {
                var day = logDate;
                int offset = logPage * PageSize;
                var (count, rows) = await Task.Run(() =>
                    (store.Count(day, day?.AddDays(1)), store.Page(offset,PageSize,day,day?.AddDays(1))));
                if (id != request) return;
                CaptionText($"Записей в выборке  {count:N0}");
                Host.Content = Log(count,rows);
            }
            else
            {
                CaptionText("Volt  1.1");
                Host.Content = Settings();
            }
        }
        catch (Exception ex)
        {
            if (id == request) Warn("Не удалось показать данные. " + ex.Message);
        }

    }
}
