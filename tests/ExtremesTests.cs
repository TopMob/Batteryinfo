using Volt.Core;

internal static class ExtremesTests
{
    private static void Check(bool success, string scenario)
    {
        if (!success) throw new Exception($"Extremes test failed: {scenario}");
    }

    public static void Run()
    {
        var t = new DateTimeOffset(2026, 12, 31, 23, 58, 0, TimeSpan.FromHours(2));
        var a = new Reading(t, PowerState.Discharging, 70, 31500, 45000, 50000, Device: "A", Manufacturer: "M", Chemistry: "LION");
        var b = a with { Time = t.AddMinutes(1), RemainingMWh = 31400, FullMWh = 44000 };
        var c = a with { Time = t.AddMinutes(2), State = PowerState.Charging, Percent = 80, RemainingMWh = 41000, FullMWh = 51000 };
        var d = c with { Time = t.AddMinutes(3) };
        var other = a with { Percent = 0, RemainingMWh = 0, FullMWh = 10000 };
        var records = Extremes.Analyze([
            d, c, b, a,
            other with { Device = "B" }, other with { Manufacturer = "N" },
            other with { Chemistry = "NiCd" }, other with { DesignMWh = null }
        ], c);
        Check(records.MinPercent == a && records.MaxPercent == c, "first occurrence by time and device grouping");
        Check(records.MinEnergy == b && records.MaxEnergy == c, "energy and percentage have independent extrema");
        Check(records.MinFull == b && records.MaxFull == c, "full estimate may exceed factory capacity");

        var empty = new Extremes();
        empty.Add(new(t, PowerState.Unknown));
        empty.Add(a with { Percent = 101, RemainingMWh = -1, FullMWh = 0 });
        empty.Add(other with { State = PowerState.NoBattery });
        Check(empty.MinPercent is null && empty.MaxEnergy is null && empty.MaxFull is null, "skip invalid data");
        empty.Add(other);
        Check(empty.MaxPercent?.Percent == 0 && empty.MinEnergy?.RemainingMWh == 0, "valid empty battery");

        string file = Path.Combine(Path.GetTempPath(), $"Volt-{Guid.NewGuid():N}.txt");
        try
        {
            var unknown = a with { Time = t.AddMinutes(4), DesignMWh = null };
            AiReport.Write(file, [a, b, c, d, unknown], "Всё", "Отбор", r => r != b);
            string report = File.ReadAllText(file);
            Check(report.Contains("1|pct|70|2026-12-31T23:58:00+02:00|80|2027-01-01T00:00:00+02:00"), "dates and time zones");
            Check(report.Contains("1|remaining_mWh|31500|") && report.Contains("1|full_mWh|45000|"), "filtered records");
            Check(report.Contains("2|full_mWh|45000|") && report.Contains("1|1|45000|90|-|10")
                && report.Contains("2|1|51000|102|-|0") && report.Contains("3|2|45000|-|-|-"), "wear capped and unavailable");
            Check(!report.Contains('·'), "no decorative dots");
        }
        finally { File.Delete(file); }
    }
}
