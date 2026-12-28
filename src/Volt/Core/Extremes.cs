namespace Volt.Core;

// Keep report and UI groupings identical without storing serial numbers.
internal readonly record struct BatteryKey(string? Name, string? Maker, string? Chemistry, int? Design)
{
    public static BatteryKey Of(Reading r) => new(r.Device, r.Manufacturer, r.Chemistry, r.DesignMWh);
}

internal sealed class Extremes
{
    public Reading? MinPercent { get; private set; }
    public Reading? MaxPercent { get; private set; }
    public Reading? MinEnergy { get; private set; }
    public Reading? MaxEnergy { get; private set; }
    public Reading? MinFull { get; private set; }
    public Reading? MaxFull { get; private set; }

    public static Extremes Analyze(IEnumerable<Reading> rows, Reading current)
    {
        var result = new Extremes();
        var key = BatteryKey.Of(current);
        foreach (var r in rows)
            if (BatteryKey.Of(r) == key) result.Add(r);
        return result;
    }

    // Percentages are rounded by Windows, so their extrema and those of
    // stored energy may occur at different times. Keep all six timestamps.
    public void Add(Reading r)
    {
        if (r.State == PowerState.NoBattery) return;
        if (r.Percent is >= 0 and <= 100)
        {
            if (MinPercent is null || r.Percent < MinPercent.Percent ||
                r.Percent == MinPercent.Percent && r.Time < MinPercent.Time) MinPercent = r;
            if (MaxPercent is null || r.Percent > MaxPercent.Percent ||
                r.Percent == MaxPercent.Percent && r.Time < MaxPercent.Time) MaxPercent = r;
        }
        if (r.RemainingMWh >= 0)
        {
            if (MinEnergy is null || r.RemainingMWh < MinEnergy.RemainingMWh ||
                r.RemainingMWh == MinEnergy.RemainingMWh && r.Time < MinEnergy.Time) MinEnergy = r;
            if (MaxEnergy is null || r.RemainingMWh > MaxEnergy.RemainingMWh ||
                r.RemainingMWh == MaxEnergy.RemainingMWh && r.Time < MaxEnergy.Time) MaxEnergy = r;
        }
        if (r.FullMWh > 0)
        {
            if (MinFull is null || r.FullMWh < MinFull.FullMWh ||
                r.FullMWh == MinFull.FullMWh && r.Time < MinFull.Time) MinFull = r;
            if (MaxFull is null || r.FullMWh > MaxFull.FullMWh ||
                r.FullMWh == MaxFull.FullMWh && r.Time < MaxFull.Time) MaxFull = r;
        }
    }
}
