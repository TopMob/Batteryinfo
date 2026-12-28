using System.Windows;
using System.Windows.Controls;
using Volt.UI;
using static Volt.UI.Elements;

namespace Volt;

public partial class MainWindow
{
    private StackPanel Settings()
    {
        var autorun = new CheckBox { Content = "Запускать Volt в трее при входе в Windows", IsChecked = Startup.Enabled };
        autorun.Click += (_,_) =>
        {
            try { Startup.Enabled = autorun.IsChecked == true; }
            catch (Exception ex) { autorun.IsChecked = !autorun.IsChecked; Warn("Не удалось изменить автозапуск. " + ex.Message); }
        };
        var startupCard = Card(Stack(Label("Фоновая работа",18,Ink,true), Space(autorun,top:15,bottom:9),
            Paragraph("При сворачивании и закрытии окна запись продолжается. Чтобы открыть окно, нажмите значок Volt в трее."),
            Space(Paragraph("Опрос каждые 10–60 секунд в зависимости от режима и уровня заряда. Во время сна сбор данных приостанавливается."),top:6),
            Space(Paragraph("Запись раз в минуту и при важных изменениях. В журнале события выделены цветом."),top:6)));
        var openFolder = ActionButton("Открыть папку", () =>
        {
            try { System.Diagnostics.Process.Start(new System.Diagnostics.ProcessStartInfo(App.Folder) { UseShellExecute = true }); }
            catch (Exception ex) { Warn(ex.Message); }
        });
        var remove = ActionButton("Очистить историю", ClearHistory);
        remove.Foreground = Paint("#FF96A9");
        remove.BorderBrush = Paint("#6A394D");
        var history = Card(Stack(Header("Хранение данных",openFolder),
            Space(Paragraph("Все замеры остаются на этом компьютере. Для передачи данных выберите «Экспорт отчёта» или нажмите Ctrl+E."),top:8),
            Space(Paragraph(App.Database),top:5),
            Space(Rule(),top:17,bottom:17),
            Columns((1,Stack(Label("Удалить все замеры",15,Ink,true),
                Space(Paragraph("Сеансы и рекорды тоже будут удалены. Сохранённые отчёты останутся."),top:4))),
                (0,Space(remove,14)))));
        var quit = Card(Header("Остановить запись и выйти",ActionButton("Завершить работу",() => app.Quit())));
        return Stack(startupCard,Space(history,top:16,bottom:16),quit);
    }

    private async void ClearHistory()
    {
        if (!Prompt.Show(this, "Очистить историю?", "Все замеры, сеансы и рекорды будут удалены без возможности восстановления.\n\n" +
            "Экспортированные файлы сохранятся. Новая история начнётся через минуту.", "Удалить всё", "Отмена", danger: true)) return;
        try
        {
            Frame.IsEnabled = false;
            request++;
            await Task.Run(() => app.Recorder.Clear(store.Clear));
            latest = live = null;
            recentRows = null;
            currentSession = null;
            historyStats = null;
            logDate = null;
            logPage = sessionPage = 0;
            Recording.ToolTip = "Ожидание нового замера";
            RefreshView();
            Prompt.Show(this, "История очищена", "Запись продолжится автоматически.");
        }
        catch (Exception ex) { Warn("Ошибка очистки истории. " + ex.Message); }
        finally { Frame.IsEnabled = true; }
    }
}
