using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using static Volt.UI.Elements;

namespace Volt.UI;

internal static class Prompt
{
    public static bool Show(Window? owner, string title, string message,
        string action = "Хорошо", string? cancel = null, bool danger = false)
    {
        if (owner?.IsVisible != true) owner = null;
        var dialog = new Window
        {
            Style = Style("BaseWindow"),
            Title = "Volt",
            Owner = owner,
            ShowInTaskbar = owner == null,
            WindowStartupLocation = owner == null ? WindowStartupLocation.CenterScreen : WindowStartupLocation.CenterOwner,
            Width = Math.Min(460, SystemParameters.WorkArea.Width),
            ResizeMode = ResizeMode.NoResize,
            SizeToContent = SizeToContent.Height,
            Background = Paint("#1B1929")
        };
        DarkTitleBar(dialog);
        var heading = Label(title, 19, danger ? "#FF9AAB" : Ink, true);
        heading.TextWrapping = TextWrapping.Wrap;
        var body = Label(message, 14, "#CEC9E1");
        body.TextWrapping = TextWrapping.Wrap;
        body.TextTrimming = TextTrimming.None;
        body.LineHeight = 21;
        var details = new ScrollViewer
        {
            MaxHeight = SystemParameters.WorkArea.Height * .55,
            HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
            VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            Content = string.IsNullOrWhiteSpace(title) || title == dialog.Title
                ? body : Stack(heading, Space(body, top: 10))
        };

        var confirm = ActionButton(action, () => dialog.DialogResult = true, "Primary");
        confirm.MinWidth = 94;
        confirm.IsDefault = !danger;
        var buttons = LineUp();
        buttons.HorizontalAlignment = HorizontalAlignment.Right;
        if (danger)
        {
            confirm.Background = Paint("#BA3450");
            cancel ??= "Отмена";
        }
        if (cancel != null)
        {
            var back = ActionButton(cancel, () => dialog.DialogResult = false);
            back.IsCancel = true;
            back.IsDefault = danger;
            buttons.Children.Add(Space(back, right: 10));
            if (danger) dialog.Loaded += (_, _) => back.Focus();
        }
        buttons.Children.Add(confirm);
        dialog.PreviewKeyDown += (_, e) =>
        {
            if (e.Key != Key.Escape && !(danger && e.Key == Key.Enter)) return;
            e.Handled = true;
            dialog.DialogResult = false;
        };
        dialog.Content = Stack(Space(details, 24, 21, 24, 22), Rule(),
            new Border { Background = Paint("#141320"), Padding = new Thickness(24, 15, 24, 15), Child = buttons });
        return dialog.ShowDialog() == true;
    }

    internal static void DarkTitleBar(Window window)
    {
        void Apply()
        {
            const int immersiveDarkMode = 20;
            int enabled = 1;
            // Older versions of Windows ignore unsupported title bar attributes.
            DwmSetWindowAttribute(new WindowInteropHelper(window).Handle, immersiveDarkMode, ref enabled, sizeof(int));
        }
        if (new WindowInteropHelper(window).Handle == 0) window.SourceInitialized += (_, _) => Apply();
        else Apply();
    }

    [DllImport("dwmapi.dll")]
    private static extern int DwmSetWindowAttribute(nint window, int attribute, ref int value, int size);
}
