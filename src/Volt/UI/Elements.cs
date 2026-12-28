using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Automation;

namespace Volt.UI;

internal static class Elements
{
    internal const string Ink = "#F3F0FE", Muted = "#ADA8C3", Blue = "#B99CFF", Green = "#4BDFB6", White = "#FFFFFF";
    internal static SolidColorBrush Paint(string hex) => new((Color)ColorConverter.ConvertFromString(hex));
    internal static Style Style(string key) => (Style)Application.Current.FindResource(key);
    internal static TextBlock Label(string s, double size = 14, string color = Ink, bool bold = false)
        => new()
        {
            Text = s, FontSize = size, Foreground = Paint(color),
            VerticalAlignment = VerticalAlignment.Center, TextTrimming = TextTrimming.CharacterEllipsis,
            FontWeight = bold ? FontWeights.SemiBold : FontWeights.Normal
        };
    internal static T Space<T>(T el, double left = 0, double top = 0, double right = 0, double bottom = 0)
        where T : FrameworkElement
    {
        el.Margin = new Thickness(left,top,right,bottom);
        return el;
    }
    internal static StackPanel Stack(params UIElement[] list)
    {
        var box = new StackPanel();
        foreach (var child in list) box.Children.Add(child);
        return box;
    }
    internal static StackPanel LineUp(params UIElement[] list)
    {
        var box = Stack(list);
        box.Orientation = Orientation.Horizontal;
        return box;
    }
    internal static Grid Columns(params (double Weight, FrameworkElement Element)[] list)
    {
        var grid = new Grid();
        foreach (var (w, el) in list)
        {
            grid.ColumnDefinitions.Add(new ColumnDefinition
            {
                Width = w switch
                {
                    0 => GridLength.Auto,
                    < 0 => new GridLength(-w),
                    _ => new GridLength(w, GridUnitType.Star)
                }
            });
            Grid.SetColumn(el,grid.Children.Count);
            grid.Children.Add(el);
        }
        return grid;
    }
    internal static Border Card(UIElement child) => new() { Style = Style("Card"), Child = child };
    internal static Border Rule() => new() { Height = 1, Background = Paint("#322F46") };
    internal static Button ActionButton(string caption, Action click, string? style = null, string? glyph = null)
    {
        var btn = new Button { Content = caption };
        if (style != null) btn.Style = Style(style);
        if (glyph != null) btn.Content = LineUp(new TextBlock { Text = caption }, Space(new Glyph(glyph), 7));
        btn.Click += (_,_) => click();
        AutomationProperties.SetName(btn, caption);
        return btn;
    }
    internal static Border Segments(string[] options, int selected, Action<int> changed)
    {
        var box = LineUp();
        for (int i = 0; i < options.Length; i++)
        {
            int index = i;
            var rb = new RadioButton { Style = Style("Segment"), Content = options[i], IsChecked = i == selected };
            rb.Checked += (_,_) => changed(index);
            box.Children.Add(rb);
        }
        return new Border { Background = Paint("#12111F"), Padding = new Thickness(3), CornerRadius = new CornerRadius(8),
            Child = box, VerticalAlignment = VerticalAlignment.Center };
    }
    internal static Border Symbol(string key, string color = Blue, int size = 36)
    {
        var brush = Paint(color);
        return new Border
        {
            Width = size, Height = size, CornerRadius = new CornerRadius(10), VerticalAlignment = VerticalAlignment.Center,
            Background = new SolidColorBrush(brush.Color) { Opacity = .12 }, Child = new Glyph(key, 19) { Foreground = brush }
        };
    }
    internal static Border Feature(string text, double? progress, string title, string line1, string line2, string glyph)
    {
        var value = Label(text, text.Length > 4 ? 29 : 36, White, true);
        value.HorizontalAlignment = HorizontalAlignment.Center;
        var ring = new Grid { Width = 130, Height = 130, Children = { new Gauge(progress), value } };
        var note = Label(line2, 13, "#E3D8FF");
        var detail = Label(line1, 15, White, true);
        detail.TextWrapping = TextWrapping.Wrap;
        detail.TextTrimming = TextTrimming.None;
        var desc = Stack(
            LineUp(new Glyph(glyph, 21) { Foreground = Brushes.White }, Space(Label(title, 21, White, true), 7)),
            Space(detail, top: 11), Space(note, top: 4));
        desc.VerticalAlignment = VerticalAlignment.Center;
        var card = Card(new Grid { Children = { new Contours(), Columns((0, ring), (1, Space(desc, 23))) } });
        card.Padding = new Thickness(24,18,14,18);
        card.BorderThickness = new Thickness(0);
        card.Background = new LinearGradientBrush(Color.FromRgb(127,75,240), Color.FromRgb(60,30,127), 29);
        return card;
    }
    internal static Grid Metric(string key, string color, string name, string value)
    {
        var content = Stack(Label(name, 13, Muted), Label(value, 21, Ink, true));
        return Columns((0,Symbol(key,color)),(1,Space(content,12)));
    }
    internal static Border Metrics(Grid a, Grid b, Grid c, Grid d)
    {
        var content = Stack(Columns((1,a),(1,b)), Space(Rule(),0,14,0,14), Columns((1,c),(1,d)));
        content.VerticalAlignment = VerticalAlignment.Center;
        return Card(content);
    }
    internal static Grid TopPair(Border hero, Border metrics)
        => Columns((.92,Space(hero,right:8)), (1.08,Space(metrics,8)));
    internal static Grid Header(string title, FrameworkElement extra)
        => Columns((1, Label(title, 18, Ink, true)), (0,extra));
    internal static TextBlock Paragraph(string text)
    {
        var p = Label(text, 13, Muted);
        p.TextWrapping = TextWrapping.Wrap;
        return p;
    }
}
