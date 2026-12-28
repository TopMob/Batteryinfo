using Volt.Core;

namespace Volt.UI;

internal static class Fmt
{
    internal const string Dash = "—";
    public static string State(PowerState value) => value switch
    {
        PowerState.Charging => "Зарядка",
        PowerState.Discharging => "Разрядка",
        PowerState.OnBattery => "От батареи",
        PowerState.PluggedIn => "От сети",
        PowerState.Full => "Заряжен",
        PowerState.NoBattery => "Нет батареи",
        _ => "Нет данных"
    };
    public static string Percent(int? v) => v is null ? Dash : v + "%";
    public static string Energy(int? v) => v is null ? Dash : $"{v / 1000d:F2} Вт ч";
    public static string Power(int? v) => v is null ? Dash : $"{v / 1000d:+0.00;−0.00;0.00} Вт";
    public static string Voltage(int? v) => v is null ? Dash : $"{v / 1000d:F2} В";
    public static string Health(double? v) => v is null ? Dash : $"{v:F1}%";
    public static string Time(TimeSpan value)
    {
        if (value.TotalMinutes < 1) return "< 1 мин";
        int minutes = (int)Math.Round(value.TotalMinutes);
        return minutes >= 60 ? $"{minutes / 60} ч {minutes % 60:00} мин" : $"{minutes} мин";
    }
    public static string Total(TimeSpan value) => value == TimeSpan.Zero ? "0 мин" : Time(value);
    public static string Stamp(DateTimeOffset t) => t.LocalDateTime.ToString("dd MMM yyyy  HH:mm:ss");
}
