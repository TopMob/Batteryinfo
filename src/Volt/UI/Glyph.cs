using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

namespace Volt.UI;

/// Small line icons on a common 24-unit grid, inheriting their label's foreground.
public sealed class Glyph : Control
{
    private static readonly Dictionary<string, string> Icons = new()
    {
        ["dashboard"]="M3 4H10V12H3Z M14 4H21V9H14Z M3 16H10V21H3Z M14 13H21V21H14Z",
        ["clock"]="M3 12A9 9 0 1 1 21 12A9 9 0 1 1 3 12 M12 7V12L15.5 14",
        ["heart"]="M3.3 13C-2 4 7 0 12 6C17 0 26 4 20.7 13L12 21Z M4.5 12H8L10 9L13.5 15L15.6 12H20",
        ["list"]="M6 3H18Q20 3 20 5V19Q20 21 18 21H6Q4 21 4 19V5Q4 3 6 3Z M8 8H16 M8 12H16 M8 16H13",
        ["gear"]="M10 2H14L14.8 4.7L17 5.8L19.6 5.1L21.6 8.6L19.8 10.6V13.4L21.6 15.4L19.6 18.9L17 18.2L14.8 19.3L14 22H10L9.2 19.3L7 18.2L4.4 18.9L2.4 15.4L4.2 13.4V10.6L2.4 8.6L4.4 5.1L7 5.8L9.2 4.7Z M9 12A3 3 0 1 0 15 12A3 3 0 1 0 9 12",
        ["download"]="M12 3V15M7 10L12 15L17 10 M4 15V19Q4 21 6 21H18Q20 21 20 19V15",
        ["bolt"]="M14 2L4 14H11L10 22L20 10H13Z",
        ["pulse"]="M2 12H7L10 4L14 20L17 12H22",
        ["battery"]="M4 6H17Q19 6 19 8V16Q19 18 17 18H4Q2 18 2 16V8Q2 6 4 6Z M22 10V14 M6 10V14M10 10V14",
        ["cycle"]="M3 11A9 9 0 0 1 18 5.3L21 8M21 3V8H16 M21 13A9 9 0 0 1 6 18.7L3 16M3 21V16H8",
        ["right"]="M4 12H20M14 6L20 12L14 18",
        ["down"]="M6 9L12 15L18 9",
        ["drain"]="M18 6L6 18M6 8V18H16",
        ["plug"]="M6 9H18V11Q18 17 12 17Q6 17 6 11Z M9 4V9M15 4V9M12 17V21",
        ["close"]="M6 6L18 18 M6 18L18 6"
    };
    public string Key { get; set; } = "";
    public Glyph() { Width = Height = 18; }
    public Glyph(string key, int size = 18) : this() { Key = key; Width = Height = size; }

    protected override void OnRender(DrawingContext dc)
    {
        if (!Icons.TryGetValue(Key, out var path)) return;
        dc.PushTransform(new ScaleTransform(ActualWidth / 24, ActualHeight / 24));
        var pen = new Pen(Foreground, 1.85) { StartLineCap = PenLineCap.Round, EndLineCap = PenLineCap.Round, LineJoin = PenLineJoin.Round };
        dc.DrawGeometry(null, pen, Geometry.Parse(path));
        dc.Pop();
    }
}
