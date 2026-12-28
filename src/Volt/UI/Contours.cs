using System.Windows;
using System.Windows.Media;

namespace Volt.UI;

internal sealed class Contours : FrameworkElement
{
    public Contours()
    {
        Margin = new Thickness(-24,-18,-14,-18);
        IsHitTestVisible = false;
    }

    protected override void OnRender(DrawingContext dc)
    {
        var w = ActualWidth;
        var h = ActualHeight;
        dc.PushClip(new RectangleGeometry(new Rect(0,0,w,h),16,16));
        for (int i = 0; i < 17; i++)
        {
            var curve = new StreamGeometry();
            using (var ctx = curve.Open())
            {
                ctx.BeginFigure(new Point(w*.22, h+15+i*4),false,false);
                ctx.BezierTo(new Point(.58*w,h-42+i*5),new Point(w*.88,h+83-i*9),
                    new Point(w+40,h-56-i*6),true,true);
            }
            var pen = new Pen(new SolidColorBrush(Color.FromArgb((byte)(30-i),225,204,255)),1);
            dc.DrawGeometry(null,pen,curve);
        }
        dc.Pop();
    }
}
