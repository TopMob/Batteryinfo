using System.Windows;
using System.Windows.Controls;
using Volt.Core;
using Volt.UI;
using static Volt.UI.Elements;
using static Volt.UI.Fmt;

namespace Volt;

public partial class MainWindow
{
    private Grid LiveMetrics(Reading r)
    {
        var active = currentSession;
        if (active != null && active.End.Time < r.Time) active = active with { End = r };
        var estimate = Sessions.EstimateRemaining(r, active);
        var charging = r.State == PowerState.Charging;
        string time = r.State switch
        {
            PowerState.Full => "Питание от сети",
            PowerState.PluggedIn => "Без зарядки",
            PowerState.NoBattery => "Проверьте подключение",
            PowerState.Unknown => "Ожидание данных",
            _ when r.Critical => "Критический заряд",
            _ when estimate != null => (charging ? "До 100%  ≈ " : "Осталось  ≈ ") + Fmt.Time(estimate.Value),
            _ when active != null => "С начала  " + Total(active.Duration),
            _ => "Прогноз недоступен"
        };
        var hero = Feature(Percent(r.Percent),r.Percent / 100d,Fmt.State(r.State),time,
            latest == null ? "" : $"Замер в {r.Time.LocalDateTime:HH:mm:ss}",
            charging ? "bolt" : r.Online == true ? "plug" : "battery");
        hero.ToolTip = "Здесь показан последний опрос. График и сеансы строятся по сохранённым замерам.";
        var metrics = Metrics(
            Metric("battery",Blue,"Запас энергии",Energy(r.RemainingMWh)),
            Metric("bolt","#FABC70","Мощность",Power(r.RateMW)),
            Metric("pulse","#80B9FF","Напряжение",Voltage(r.VoltageMV)),
            Metric("heart",Green,"Здоровье",Fmt.Health(r.Health)));
        return TopPair(hero,metrics);
    }

    private StackPanel Overview(Reading r, List<Reading> rows, DateTimeOffset now)
    {
        var sessions = Sessions.Analyze(rows);
        currentSession = sessions.FirstOrDefault(x => x.IsActive);
        overviewHeader = new ContentControl { Content = LiveMetrics(r), HorizontalContentAlignment = HorizontalAlignment.Stretch };
        var range = Segments(["1 ч","6 ч","24 ч","7 дней"],graphRange, i => { graphRange = i; RefreshView(); });
        int hours = new[] {1,6,24,168}[graphRange];
        var from = now.AddHours(-hours);
        var visible = rows.Where(x => x.Time >= from).ToList();
        string sampled = $"Замеров  {visible.Count:N0}";
        var legend = LineUp(Space(Legend(Green,"Зарядка"),right:19), Space(Legend(Blue,"Разрядка"),right:19),Legend("#80B9FF","От сети"));
        var graph = Card(Stack(
            Header("Уровень заряда", range),
            Space(new LevelChart(visible,from,now),top:13,bottom:9),
            Columns((1,legend),(0,Label(sampled,13,Muted)))));
        var recent = Stack(Header("Последние сеансы",ActionButton("Все сеансы",() => Nav1.IsChecked = true,"Flat","right")));
        if (sessions.Count == 0) recent.Children.Add(Space(Paragraph("Здесь появятся сеансы при зарядке или работе от батареи."),top:12,bottom:5));
        foreach (var s in sessions.Take(2))
            recent.Children.Add(Space(SessionRow(s), top:12));
        return Stack(overviewHeader,Space(graph,top:16,bottom:16),Card(recent));
    }

    private static StackPanel Legend(string color,string caption)
        => LineUp(Space(new Border { Background = Paint(color), Width = 17, Height = 3, CornerRadius = new CornerRadius(1.5) },right:7),
            Label(caption,13,Muted));

    private static Grid SessionRow(Session s)
    {
        bool charge = s.State == PowerState.Charging;
        var start = s.Start.Time.LocalDateTime;
        var end = s.End.Time.LocalDateTime;
        string date = start.Date == end.Date ? $"{start:d MMM}   {start:HH:mm} – {end:HH:mm}" :
            $"{start:d MMM HH:mm} – {end:d MMM HH:mm}";
        string status = s.IsActive ? "Сейчас" : s.Interrupted ? "Прерван" : "Завершён";
        var row = Columns(
            (1.1,LineUp(Symbol(charge ? "bolt" : "drain", charge ? Green : Blue,32),Space(Label(Fmt.State(s.State),14,Ink,true),10))),
            (1.56,Label(date,13,Muted)),(1,Label($"{Percent(s.Start.Percent)}   →   {Percent(s.End.Percent)}",14,Ink,true)),
            (.78,Label(s.Duration == TimeSpan.Zero ? "1 замер" : Total(s.Duration),14,Ink,true)),
            (-92,new TextBlock { Text = status, FontSize = 13, TextAlignment = TextAlignment.Right, VerticalAlignment = VerticalAlignment.Center, Foreground = Paint(s.IsActive ? Green : Muted), FontWeight = FontWeights.SemiBold }));
        row.ToolTip = $"{Stamp(s.Start.Time)} — {Stamp(s.End.Time)}\n{Energy(s.Start.RemainingMWh)} → {Energy(s.End.RemainingMWh)}";
        return row;
    }

    private StackPanel Health(Reading r, Extremes stats, List<Reading> days, DateTimeOffset now)
    {
        double? wear = r.Health is double h ? Math.Max(0,100-h) : null;
        var hero = Feature(Fmt.Health(r.Health), r.Health / 100d, "Здоровье",
            $"Износ  {Fmt.Health(wear)}", "От заводской ёмкости","heart");
        hero.ToolTip = "Здоровье = полная ёмкость / заводская ёмкость × 100%. Оценка контроллера может превышать 100%.";
        var metrics = Metrics(
            Metric("battery", Blue, "Полная сейчас", Energy(r.FullMWh)),
            Metric("bolt", Green, "С завода", Energy(r.DesignMWh)),
            Metric("cycle", "#80B9FF", "Циклы", r.Cycles?.ToString("N0") ?? Dash),
            Metric("pulse", "#FABC70", "Температура", r.TemperatureC is double t ? $"{t:F1} °C" : Dash));
        static StackPanel ReadingCell(Reading? point, string value) =>
            Stack(Label(value,16,Ink,true), Label(point == null ? "Нет данных" : Stamp(point.Time),12,Muted));
        static Grid StatRow(string name, Reading? min, Reading? max, Func<Reading?,string> format)
            => Columns((1.17,Label(name)),(1,ReadingCell(min,format(min))),(1,ReadingCell(max,format(max))));
        var statsCard = Card(Stack(
            Header("За время наблюдений",Label("Только сохранённые замеры",13,Muted)),
            Space(Columns((1.17,Label("Показатель",13,Muted)),(1,Label("Минимум",13,Muted)),(1,Label("Максимум",13,Muted))),top:15,bottom:8),
            Rule(),Space(StatRow("Уровень заряда",stats.MinPercent,stats.MaxPercent,x=>Percent(x?.Percent)),top:7,bottom:7),
            Rule(),Space(StatRow("Запас энергии",stats.MinEnergy,stats.MaxEnergy,x=>Energy(x?.RemainingMWh)),top:7,bottom:7),
            Rule(),Space(StatRow("Полная ёмкость",stats.MinFull,stats.MaxFull,x=>Energy(x?.FullMWh)),top:7)));

        var since = days.Count > 0 && days[0].Time < now.AddDays(-7) ? days[0].Time : now.AddDays(-7);
        var chart = Card(Stack(Header("Полная ёмкость в Вт ч", Label("Последний замер за каждый день",13,Muted)),
            Space(new LevelChart(days,since,now,true),top:15),
            Space(Paragraph("Показания контроллера меняются при калибровке. Оценивайте износ по динамике за несколько недель."),top:10)));
        string chemistry = r.Chemistry == "LION" ? "Li-ion" : r.Chemistry ?? Dash;
        var info = Card(Stack(Header("Сведения о батарее",Label(chemistry,14,Muted)),
            Space(Paragraph($"Модель  {r.Device ?? Dash}     Производитель  {r.Manufacturer ?? Dash}"),top:8),
            Space(Paragraph("Прочерк означает, что устройство не передало значение. Батареи с одинаковыми характеристиками учитываются вместе."),top:8)));
        return Stack(TopPair(hero,metrics),Space(statsCard,top:16),Space(chart,top:16),Space(info,top:16));
    }
}
