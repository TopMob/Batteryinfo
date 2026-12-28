using System.ComponentModel;
using System.Diagnostics;
using System.Globalization;
using System.Windows;
using System.Windows.Controls;
using Microsoft.Win32;
using Volt.Core;

namespace Volt.UI;

internal partial class ExportWindow : Window
{
    private readonly HistoryStore store;
    private CancellationTokenSource? counter;
    internal bool IsWriting { get; private set; }

    internal ExportWindow(HistoryStore store)
    {
        this.store = store;
        InitializeComponent();
        Prompt.DarkTitleBar(this);
        MaxHeight = SystemParameters.WorkArea.Height;
        FromDay.SelectedDate = ToDay.SelectedDate = DateTime.Today;
        Loaded += (_, e) => { FormatChanged(this, e); Changed(this, e); };
        Closed += (_, _) => counter?.Cancel();
    }

    protected override void OnClosing(CancelEventArgs e)
    {
        base.OnClosing(e);
        if (IsWriting) e.Cancel = true;
    }

    private void FormatChanged(object sender, RoutedEventArgs e)
    {
        if (!IsLoaded) return;
        Explanation.Text = TextReport.IsChecked == true
            ? "Один файл для чата с ИИ. Содержит сводку, сеансы, замеры и пояснения к показателям."
            : "Все выбранные замеры для таблиц. Время включает смещение UTC. Кодировка UTF-8, разделитель — запятая.";
    }

    private void InvalidDate(object? sender, DatePickerDateValidationErrorEventArgs e)
    {
        e.ThrowException = false;
        // A DatePicker normally restores the previous date on an invalid edit.
        // Leave the field empty instead of exporting a day the user did not choose.
        if (sender is DatePicker picker) picker.SelectedDate = null;
    }

    private static DateTimeOffset LocalMinute(DatePicker day, TextBox time)
    {
        if (!day.SelectedDate.HasValue || !TimeOnly.TryParseExact(time.Text.Trim(), "HH:mm",
                CultureInfo.InvariantCulture, DateTimeStyles.None, out var clock))
            throw new ArgumentException("Укажите обе даты и время в формате ЧЧ:ММ.");
        var local = DateTime.SpecifyKind(day.SelectedDate.Value.Date + clock.ToTimeSpan(), DateTimeKind.Unspecified);
        if (TimeZoneInfo.Local.IsInvalidTime(local))
            throw new ArgumentException("Из-за перевода часов такого местного времени нет. Выберите другое время.");
        return new DateTimeOffset(local);
    }

    private sealed record Selection(DateTimeOffset? From, DateTimeOffset? Until, string Period,
        string Description, Func<Reading, bool>? Include);

    private Selection GetSelection()
    {
        DateTimeOffset? from = null, until = null;
        string period = "Вся история";
        if (Custom.IsChecked == true)
        {
            from = LocalMinute(FromDay, FromTime);
            var end = LocalMinute(ToDay, ToTime);
            if (from > end) throw new ArgumentException("Конец периода должен быть не раньше начала.");
            until = end.AddMinutes(1);
            period = $"С {from:dd.MM.yyyy HH:mm zzz} по {end:dd.MM.yyyy HH:mm zzz} включительно";
        }
        else if (All.IsChecked != true)
        {
            int hours = Week.IsChecked == true ? 168 : TwoDays.IsChecked == true ? 48 : 24;
            var now = DateTimeOffset.Now;
            from = now.AddHours(-hours).ToLocalTime();
            until = now;
            period = $"С {from:dd.MM.yyyy HH:mm:ss zzz} до {until:dd.MM.yyyy HH:mm:ss zzz}";
        }

        bool charge = Charging.IsChecked == true, drain = Discharging.IsChecked == true;
        bool mains = Plugged.IsChecked == true, other = Other.IsChecked == true;
        var states = new List<string>();
        if (charge) states.Add("зарядка");
        if (drain) states.Add("разрядка и работа от батареи");
        if (mains) states.Add("от сети без зарядки, включая полный заряд");
        if (other) states.Add("нет батареи или неизвестен режим");
        if (states.Count == 0) throw new ArgumentException("Выберите хотя бы один режим питания.");

        bool Include(Reading row) => row.State switch
        {
            PowerState.Charging => charge,
            PowerState.Discharging or PowerState.OnBattery => drain,
            PowerState.Full or PowerState.PluggedIn => mains,
            _ => other
        };
        return states.Count == 4 ? new(from, until, period, "все режимы", null) :
            new(from, until, period, string.Join(", ", states), Include);
    }

    private async void Changed(object sender, RoutedEventArgs e)
    {
        if (!IsLoaded || IsWriting) return;
        counter?.Cancel();
        using var request = new CancellationTokenSource();
        counter = request;
        var token = request.Token;
        Dates.Visibility = Custom.IsChecked == true ? Visibility.Visible : Visibility.Collapsed;
        PeriodHint.Text = Custom.IsChecked == true ? "Местное время. Последняя минута включена в отчёт."
            : All.IsChecked == true ? "Все сохранённые записи с начала наблюдений." : "Период отсчитывается от момента экспорта.";
        Alert.Visibility = Visibility.Collapsed;
        CountLabel.Text = "Подсчёт записей…";
        Save.IsEnabled = false;
        try
        {
            var s = GetSelection();
            await Task.Delay(150, token);
            int count = await Task.Run(() =>
            {
                if (s.Include == null) return store.Count(s.From, s.Until);
                int n = 0;
                foreach (var row in store.Stream(s.From, s.Until))
                {
                    token.ThrowIfCancellationRequested();
                    if (s.Include(row)) n++;
                }
                return n;
            }, token);
            if (token.IsCancellationRequested) return;
            var noun = (count % 100) is >= 11 and <= 14 ? "записей" : (count % 10) switch
            {
                1 => "запись",
                >= 2 and <= 4 => "записи",
                _ => "записей"
            };
            CountLabel.Text = count == 0 ? "Нет подходящих записей" : $"{count:N0} {noun} в отчёте";
            Save.IsEnabled = count > 0;
        }
        catch (OperationCanceledException) { }
        catch (Exception ex)
        {
            if (token.IsCancellationRequested) return;
            CountLabel.Text = "Проверьте параметры";
            ShowError(ex.Message);
        }
        finally
        {
            if (counter == request) counter = null;
        }
    }

    private void ShowError(string message)
    {
        Alert.Text = message;
        Alert.Visibility = Visibility.Visible;
    }

    private void CancelClick(object sender, RoutedEventArgs e) => Close();

    private async void SaveClick(object sender, RoutedEventArgs e)
    {
        if (IsWriting) return;
        Alert.Visibility = Visibility.Collapsed;
        bool txt = TextReport.IsChecked == true;
        string extension = txt ? ".txt" : ".csv";
        try
        {
            var selection = GetSelection();
            var dialog = new SaveFileDialog
            {
                Title = "Сохранить отчёт Volt",
                FileName = $"Volt {DateTime.Now:yyyy-MM-dd HH-mm}{extension}",
                DefaultExt = extension,
                Filter = txt ? "Отчёт для ИИ (*.txt)|*.txt" : "Таблица (*.csv)|*.csv",
                AddExtension = true,
                OverwritePrompt = true
            };
            if (dialog.ShowDialog(this) != true) return;
            string path = dialog.FileName;
            store.CheckExportPath(path);
            if (!string.Equals(Path.GetExtension(path), extension, StringComparison.OrdinalIgnoreCase))
                throw new ArgumentException($"Для выбранного формата укажите расширение {extension}");

            IsWriting = true;
            Options.IsEnabled = Cancel.IsEnabled = Save.IsEnabled = false;
            CountLabel.Text = "Сохранение отчёта…";
            await Task.Run(() =>
            {
                if (txt) AiReport.Write(path, store.Stream(selection.From, selection.Until),
                    selection.Period, selection.Description, selection.Include);
                else store.ExportCsv(path, selection.From, selection.Until, selection.Include);
            });
            IsWriting = false;
            if (Prompt.Show(this, "Отчёт сохранён", path, "Показать в папке", "Готово"))
            {
                try { Process.Start("explorer.exe", $"/select,\"{path}\""); }
                catch (Exception ex) { Prompt.Show(this, "Не удалось открыть папку", ex.Message); }
            }
            DialogResult = true;
        }
        catch (Exception ex)
        {
            IsWriting = false;
            Options.IsEnabled = Cancel.IsEnabled = Save.IsEnabled = true;
            CountLabel.Text = "Файл не сохранён";
            ShowError(ex.Message);
        }
    }
}
