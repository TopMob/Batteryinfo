using System.Globalization;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Input;
using System.Windows.Media;
using Volt.Core;

namespace Volt.UI;

internal sealed class LevelChart : FrameworkElement
{
    private readonly Reading[] points;
    private readonly DateTimeOffset from, until;
    private readonly double low, high;
    private readonly bool capacity;
    private readonly Typeface font = new("Segoe UI");
    private readonly Brush blue = Paint("#B99CFF"), green = Paint("#4BDFB6"), muted = Paint("#ADA8C3");
    private readonly Brush mains = Paint("#80B9FF");
    private readonly Pen grid = new(Paint("#37344D"), 1) { DashStyle = new DashStyle([3, 3], 0) };
    private Point? pointer;
    private DrawingGroup? background;
    private (Size Size, double Dpi) renderedAt;
    private static SolidColorBrush Paint(string hex) => new((Color)ColorConverter.ConvertFromString(hex));
    private double Value(Reading r) => capacity ? r.FullMWh!.Value / 1000d : r.Percent!.Value;
    private Brush ColorFor(Reading r) => capacity ? blue : r.State switch { PowerState.Charging => green, PowerState.Full or PowerState.PluggedIn => mains, _ => blue };

    public LevelChart(List<Reading> rows, DateTimeOffset start, DateTimeOffset end, bool capacity = false)
    {
        this.capacity = capacity;
        Height = 156;
        points = rows.Where(x => capacity ? x.FullMWh is > 0 : x.Percent is >= 0 and <= 100).ToArray();
        (from, until) = (start, end);
        (low, high) = (0, 100);
        if (points.Length > 0 && capacity)
        {
            low = Math.Max(0, Math.Floor(points.Min(Value)) - 1);
            high = Math.Ceiling(points.Max(Value)) + 1;
            high = low + 4 * Math.Ceiling((high - low) / 4);
        }
        AutomationProperties.SetName(this, capacity ? "Полная ёмкость по дням" : "Уровень заряда по времени");
        Cursor = Cursors.Cross;
        MouseMove += (_, e) => { pointer = e.GetPosition(this); InvalidateVisual(); };
        MouseLeave += (_, _) => { pointer = null; InvalidateVisual(); };
    }

    private FormattedText Text(string text, Brush brush, int size = 12) => new(text, CultureInfo.CurrentCulture,
        FlowDirection.LeftToRight, font, size, brush, VisualTreeHelper.GetDpi(this).PixelsPerDip);

    protected override void OnRender(DrawingContext dc)
    {
        var w = ActualWidth;
        var h = ActualHeight;
        if (w < 100 || h < 60) return;
        var plot = new Rect(47, 10, w - 66, h - 40);
        var key = (RenderSize, VisualTreeHelper.GetDpi(this).PixelsPerDip);
        // A chart owns an immutable snapshot. Moving the pointer only changes
        // the overlay, so retain the geometry and all axis labels until resize.
        if (background == null || key != renderedAt)
        {
            background = new DrawingGroup();
            using (var ctx = background.Open()) DrawSeries(ctx, plot);
            background.Freeze();
            renderedAt = key;
        }
        dc.DrawDrawing(background);
        if (points.Length != 0 && pointer is Point mouse) DrawCursor(dc, plot, mouse);
    }

    private double X(Rect plot, Reading r) => plot.Left + Math.Clamp((r.Time - from) / (until - from), 0, 1) * plot.Width;
    private double Y(Rect plot, Reading r) => plot.Bottom - (Value(r) - low) / (high - low) * plot.Height;

    private void DrawSeries(DrawingContext dc, Rect plot)
    {
        double w = ActualWidth, h = ActualHeight;
        dc.DrawRectangle(Brushes.Transparent, null, new Rect(0,0,w,h));
        for (int i = 0; i <= 4; i++)
        {
            double y = Math.Round(plot.Top + i * plot.Height / 4) + .5;
            var t = Text($"{high - (high - low) * i / 4:0}" + (capacity ? "" : "%"), muted);
            dc.DrawText(t, new Point(plot.Left - t.Width - 12, y - t.Height / 2));
            dc.DrawLine(grid, new Point(plot.Left, y), new Point(plot.Right, y));
        }

        int ticks = w > 825 ? 6 : 4;
        for (int i = 0; i <= ticks; i++)
        {
            var time = from + (until - from) * ((double)i / ticks);
            string label = time.ToLocalTime().ToString((until - from).TotalDays >= 3 ? "d MMM" : "HH:mm");
            var t = Text(label, muted);
            double x = plot.Left + plot.Width * i / ticks;
            dc.DrawText(t, new Point(Math.Min(w - t.Width, x - t.Width / 2), plot.Bottom + 9));
        }

        if (points.Length == 0)
        {
            var msg = Text("За этот период нет измерений", muted, 14);
            dc.DrawRoundedRectangle(Paint("#1B1929"), null, new Rect((w - msg.Width) / 2 - 10, (h - msg.Height) / 2 - 15, msg.Width+20,msg.Height+10), 4, 4);
            dc.DrawText(msg, new Point((w - msg.Width) / 2, (h - msg.Height) / 2 - 10));
            return;
        }

        bool Connected(int i) => BatteryKey.Of(points[i]) == BatteryKey.Of(points[i-1]) &&
            (capacity ? (points[i].Time.Date - points[i-1].Time.Date).Days == 1 :
             !points[i].BreakBefore && (points[i].Time - points[i-1].Time).TotalSeconds <= 90);
        int start = 0;
        while (start < points.Length)
        {
            int end = start;
            var paint = ColorFor(points[start]);
            while (end + 1 < points.Length && Connected(end + 1) && ColorFor(points[end]) == paint) end++;
            Point P(int i) => new(X(plot, points[i]), Y(plot, points[i]));
            if (start == end) dc.DrawEllipse(paint, null, P(end), 2.5, 2.5);
            else
            {
                var outline = new StreamGeometry();
                using (var ctx = outline.Open())
                {
                    ctx.BeginFigure(P(start), true, true);
                    for (int i = start + 1; i <= end; i++) ctx.LineTo(P(i), true, false);
                    ctx.LineTo(new Point(X(plot, points[end]), plot.Bottom), false, false);
                    ctx.LineTo(new Point(X(plot, points[start]), plot.Bottom), false, false);
                    ctx.LineTo(P(start), false, false);
                }
                var color = ((SolidColorBrush)paint).Color;
                var area = new LinearGradientBrush(Color.FromArgb(62,color.R,color.G,color.B),
                    Color.FromArgb(3,color.R,color.G,color.B), 90);
                dc.DrawGeometry(area, new Pen(paint, 2.5) { LineJoin = PenLineJoin.Round }, outline);
            }
            start = end + 1 < points.Length && Connected(end + 1) ? end : end + 1;
        }
        var last = points[^1];
        dc.DrawEllipse(ColorFor(last), new Pen(Paint("#1B1929"), 2), new Point(X(plot,last), Y(plot,last)), 5, 5);
    }

    private void DrawCursor(DrawingContext dc, Rect plot, Point mouse)
    {
        int leftIndex = 0, rightIndex = points.Length - 1;
        while (leftIndex < rightIndex)
        {
            int mid = (leftIndex + rightIndex) / 2;
            if (X(plot, points[mid]) < mouse.X) leftIndex = mid + 1;
            else rightIndex = mid;
        }
        var r = points[leftIndex];
        if (leftIndex > 0 && mouse.X - X(plot, points[leftIndex - 1]) < X(plot, r) - mouse.X)
            r = points[leftIndex - 1];
        double x = X(plot, r), y = Y(plot, r), w = ActualWidth;
        if (Math.Abs(x - mouse.X) > Math.Max(16, 1.5 * plot.Width / (until-from).TotalMinutes)) return;
        dc.DrawLine(new Pen(Paint("#AABAD5"), 1), new Point(x, plot.Top), new Point(x, plot.Bottom));
        dc.DrawEllipse(ColorFor(r), new Pen(Paint("#1B1929"), 2), new Point(x, y), 5, 5);
        string value = capacity ? $"{Fmt.Energy(r.FullMWh)}   {Fmt.Health(r.Health)}" :
            $"{Fmt.Percent(r.Percent)}   {Fmt.State(r.State)}   {Fmt.Power(r.RateMW)}";
        var tip = Text($"{r.Time.LocalDateTime:dd MMM HH:mm:ss}    {value}", Brushes.White, 13);
        double left = Math.Clamp(x - tip.Width/2, 0, Math.Max(0,w - tip.Width - 24));
        double top = y > plot.Top + 48 ? y - 47 : y + 13;
        dc.DrawRoundedRectangle(Paint("#38314F"), null, new Rect(left, top, tip.Width+24, tip.Height+14), 7,7);
        dc.DrawText(tip, new Point(left + 12, top + 7));
    }
}

internal sealed class Gauge(double? fraction) : FrameworkElement
{
    protected override void OnRender(DrawingContext dc)
    {
        var c = new Point(ActualWidth/2, ActualHeight/2);
        double radius = Math.Min(c.X, c.Y) - 6;
        if (radius < 1) return;
        var pen = new Pen(Brushes.White, 9) { StartLineCap = PenLineCap.Round, EndLineCap = PenLineCap.Round };
        dc.DrawEllipse(null, new Pen(new SolidColorBrush(Color.FromArgb(54,255,255,255)), 9), c, radius,radius);
        if (fraction is not > 0) return;
        if (fraction >= 1) { dc.DrawEllipse(null,pen,c,radius,radius); return; }
        double angle = fraction.Value * 2 * Math.PI;
        var path = new StreamGeometry();
        using (var ctx = path.Open())
        {
            ctx.BeginFigure(new Point(c.X, c.Y - radius), false, false);
            ctx.ArcTo(new Point(c.X + radius * Math.Sin(angle), c.Y - radius * Math.Cos(angle)),
                new Size(radius, radius), 0, fraction > .5, SweepDirection.Clockwise, true, true);
        }
        dc.DrawGeometry(null, pen, path);
    }
}
