using Volt.Core;
using static Volt.Core.PowerState;

internal static class SessionTests
{
    private static readonly DateTimeOffset Epoch = new(2026, 12, 28, 23, 58, 0, TimeSpan.FromHours(3));
    private static Reading Sample(int seconds, PowerState state, int percent) =>
        new(Epoch.AddSeconds(seconds), state, percent, Device: "A");

    private static void Check(bool success, string scenario)
    {
        if (!success) throw new Exception($"Session test failed: {scenario}");
    }

    public static void Run()
    {
        Check(Sessions.Analyze([]).Count == 0, "empty history");
        Check(Sessions.Analyze([Sample(0, Full, 100), Sample(60, PluggedIn, 98)]).Count == 0, "idle");
        var first = Sample(0, Charging, 98);
        var second = Sample(60, Charging, 99);
        var full = Sample(120, Full, 100);
        var charge = Sessions.Analyze([first, second, full]).Single();
        Check(!charge.Interrupted && !charge.IsActive && charge.Start == first && charge.End == full &&
              charge.Duration == TimeSpan.FromMinutes(2), "capture completion across midnight");

        var rows = new[] { Sample(0, OnBattery, 80), Sample(60, Discharging, 79), Sample(120, Charging, 78),
                           Sample(180, Charging, 79), Sample(240, Discharging, 78) };
        var sessions = Sessions.Analyze(rows);
        Check(sessions.Count == 3 && sessions[0].IsActive && sessions[0].Duration == TimeSpan.Zero,
            "newest session first, active from first observation");
        Check(sessions[2].State == Discharging && sessions[2].Start == rows[0] &&
              sessions[2].End == sessions[1].Start && sessions[2].Duration.TotalSeconds == 120,
            "merge battery fallback, shared transition");
        Check(sessions[1].End == rows[3] && sessions[1].Duration.TotalSeconds == 60 &&
              !sessions[1].Interrupted, "exclude measurement already moving in opposite direction");

        foreach (var next in new[] { Sample(151, Charging, 100), Sample(55, Charging, 99),
                                     full with { State = Charging, BreakBefore = true },
                                     full with { State = Charging, Device = "B" } })
        {
            var split = Sessions.Analyze([first, second, next]);
            Check(split.Count == 2 && split[1].Interrupted && split[1].End == second &&
                  split[0].IsActive && split[0].Start == next, "gap, rollback, restart or swap");
        }
        foreach (var state in new[] { Unknown, NoBattery })
        {
            var closed = Sessions.Analyze([first, second, full with { State = state }]).Single();
            Check(closed.Interrupted && closed.End == second && !closed.IsActive, "sensor loss");
        }
        var withOffset = Sample(150, Charging, 99);
        withOffset = withOffset with { Time = withOffset.Time.ToOffset(TimeSpan.FromHours(-2)) };
        Check(Sessions.Analyze([first, second, withOffset]).Single().Duration.TotalSeconds == 150,
            "90-second boundary, UTC offset change");

        var live = Sample(0, Charging, 80) with
            { RemainingMWh = 40000, FullMWh = 50000, RateMW = 20000, RemainingSeconds = 600 };
        Check(Sessions.EstimateRemaining(live, null)?.TotalMinutes == 30, "charge from rate, not Windows runtime");
        live = live with { State = Discharging, RateMW = -20000 };
        Check(Sessions.EstimateRemaining(live, null)?.TotalMinutes == 10, "prefer Windows runtime");
        Check(Sessions.EstimateRemaining(live with { RemainingSeconds = int.MaxValue }, null)?.TotalHours == 2,
            "ignore unsupported runtime");
        Check(Sessions.EstimateRemaining(live with { State = PluggedIn }, null) == null, "idle has no ETA");
        Check(Sessions.EstimateRemaining(live with { RemainingSeconds = null, RateMW = 500 }, null) == null,
            "wrong rate sign");
        Check(Sessions.EstimateRemaining(first, null) == null, "not enough data");
        var trend = Sessions.Analyze([Sample(0, OnBattery, 83), Sample(60, Discharging, 82),
            Sample(120, Discharging, 82), Sample(180, Discharging, 80)]).Single();
        Check(Sessions.EstimateRemaining(trend.End, trend)?.TotalMinutes == 80, "discharge trend");
        Check(Sessions.EstimateRemaining(trend.End, trend with { IsActive = false }) == null, "ignore stale trend");
        var slow = trend with { Start = Sample(0, Discharging, 81) };
        Check(Sessions.EstimateRemaining(slow.End, slow) == null, "too little change");
        var rising = Sessions.Analyze([Sample(0, Charging, 50), Sample(60, Charging, 51),
            Sample(120, Charging, 52), Sample(180, Charging, 53)]).Single();
        Check(Sessions.EstimateRemaining(rising.End, rising)?.TotalMinutes == 47, "charge trend");
    }
}
