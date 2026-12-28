namespace Volt.Core;

public enum PowerState { Unknown, Charging, Discharging, PluggedIn, Full, OnBattery, NoBattery }

/// One observation. Time includes its original local UTC offset. Power is positive when charging.
public sealed record Reading(
    DateTimeOffset Time,
    PowerState State,
    int? Percent = null,
    int? RemainingMWh = null,
    int? FullMWh = null,
    int? DesignMWh = null,
    int? RateMW = null,
    int? VoltageMV = null,
    int? Cycles = null,
    double? TemperatureC = null,
    bool? Online = null,
    string? Device = null,
    string? Manufacturer = null,
    string? Chemistry = null,
    int? RemainingSeconds = null,
    bool Critical = false,
    bool BreakBefore = false,
    bool IsEvent = false)
{
    public double? Health => DesignMWh > 0 && FullMWh > 0 ? 100.0 * FullMWh / DesignMWh : null;
}
