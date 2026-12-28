using System.Windows;
using System.Windows.Controls;
using System.Windows.Automation;
using Volt.Core;
using Volt.UI;
using static Volt.UI.Elements;
using static Volt.UI.Fmt;

namespace Volt;

public partial class MainWindow
{
    private const int PageSize = 30;

    private Grid Pager(int count, int index, Action<int> move)
    {
        int pages = Math.Max(1, (count + PageSize - 1) / PageSize);
        void Go(int target) { move(target); Scroll.ScrollToTop(); RefreshView(); }
        var previous = ActionButton("Назад", () => Go(index - 1));
        var next = ActionButton("Далее", () => Go(index + 1));
        previous.IsEnabled = index > 0;
        next.IsEnabled = index + 1 < pages;
        return Columns((1,Label($"Страница {index+1} из {pages}",13,Muted)),(0,previous),(0,Space(next,8)));
    }

    private StackPanel SessionList(List<Session> sessions)
    {
        var period = Segments(["24 ч","7 дней","30 дней","Всё время"], sessionRange,
            i => { sessionRange = i; sessionPage = 0; RefreshView(); });
        var filters = Segments(["Все","Разрядка","Зарядка"],sessionType,
            i => { sessionType = i; sessionPage = 0; RefreshView(); });
        Grid Summary(PowerState mode, string title, string glyph, string color)
        {
            var list = sessions.Where(s => s.State == mode && s.Duration > TimeSpan.Zero).ToList();
            var total = TimeSpan.FromTicks(list.Sum(s => s.Duration.Ticks));
            var longest = list.MaxBy(s => s.Duration);
            var panel = Stack(Label(title,14,Muted), Label(longest == null ? Dash : Total(total),26,Ink,true),
                Space(Label(longest == null ? "Недостаточно замеров" :
                    $"Самый долгий сеанс  {Total(longest.Duration)}",13,Muted),top:5));
            return Columns((0,Symbol(glyph,color,46)), (1,Space(panel,16)));
        }
        var top = Columns((1,Space(Card(Summary(PowerState.Discharging,"Время от батареи","drain",Blue)),right:8)),
            (1,Space(Card(Summary(PowerState.Charging,"Время зарядки","bolt",Green)),8)));
        var list = Stack(Columns((0,filters),(1,new Border()),(0,period)),Space(Rule(),top:17));
        if (sessionType != 0) sessions = sessions.Where(s => s.State == (sessionType == 1 ? PowerState.Discharging : PowerState.Charging)).ToList();
        sessionPage = Math.Min(sessionPage, Math.Max(0,(sessions.Count-1)/PageSize));
        foreach (var s in sessions.Skip(sessionPage * PageSize).Take(PageSize))
        {
            list.Children.Add(Space(SessionRow(s),top:10,bottom:10));
            list.Children.Add(Rule());
        }
        if (sessions.Count == 0) list.Children.Add(Space(Paragraph("За выбранный период таких сеансов нет."),top:18));
        if (sessions.Count > PageSize) list.Children.Add(Space(Pager(sessions.Count, sessionPage, n => sessionPage = n),top:14));
        return Stack(top,Space(Paragraph("Суммы за период включают только измеренные интервалы. Сон, перезапуск и паузы дольше 90 секунд прерывают сеанс."),top:13,bottom:15),Card(list));
    }

    private Border Log(int count, List<Reading> rows)
    {
        var day = new DatePicker { SelectedDate = logDate, DisplayDateEnd = DateTime.Today, Width = 151,
            Padding = new Thickness(5), ToolTip = "Выбрать день", BorderBrush = Paint("#443F5D") };
        AutomationProperties.SetName(day, "Дата замеров");
        day.SelectedDateChanged += (_,_) => { logDate = day.SelectedDate; logPage = 0; RefreshView(); };
        var controls = LineUp(day, Space(ActionButton("Все даты", () => { logDate = null; logPage = 0; RefreshView(); }), 8));
        var list = Stack(Columns((0,controls),(1,Space(Pager(count,logPage,n => logPage = n),24))));
        Grid Row(bool title, params string[] s)
        {
            double[] sizes = [1.65, 1.15, .69, 1, 1, 1, .84];
            return Columns(s.Select((text,i) => (sizes[i],(FrameworkElement)Label(text,13,
                title ? Muted : i == 2 ? Blue : Ink, !title && i == 2))).ToArray());
        }
        list.Children.Add(Space(Row(true,"Дата и время","Режим","Заряд","Запас","Полная","Мощность","Вольты"),top:20,bottom:10));
        list.Children.Add(Rule());
        if (rows.Count == 0) list.Children.Add(Space(Paragraph("За выбранный день нет записей. Выберите другую дату или покажите всю историю."),top:18));
        foreach (var r in rows)
        {
            var row = Row(false, r.Time.LocalDateTime.ToString("dd MMM yy  HH:mm:ss"), Fmt.State(r.State),
                Percent(r.Percent), Energy(r.RemainingMWh), Energy(r.FullMWh), Power(r.RateMW), Voltage(r.VoltageMV));
            row.Background = r.IsEvent ? Paint("#35294F") : System.Windows.Media.Brushes.Transparent;
            if (r.IsEvent) ((TextBlock)row.Children[1]).FontWeight = FontWeights.SemiBold;
            row.ToolTip = $"{r.Time:yyyy-MM-dd HH:mm:ss zzz}    {r.Device}\nС завода  {Energy(r.DesignMWh)}    Здоровье  {Fmt.Health(r.Health)}    Циклы  {r.Cycles?.ToString() ?? Dash}" +
                (r.IsEvent ? "\nСобытие питания или порог заряда" : "") +
                (r.BreakBefore ? "\nНачало записи после запуска или паузы" : "");
            list.Children.Add(Space(row,top:9,bottom:9));
            list.Children.Add(Rule());
        }
        if (count > PageSize) list.Children.Add(Space(Pager(count, logPage, n => logPage = n),top:16));
        return Card(list);
    }
}
