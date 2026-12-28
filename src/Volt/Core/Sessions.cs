namespace Volt.Core;

/// A measured stretch of charging or battery use. IsActive refers to the newest
/// reading in the input, and Interrupted means we did not observe the stop.
internal sealed record Session(
    PowerState State, Reading Start, Reading End, bool IsActive, bool Interrupted)
{
    public TimeSpan Duration => End.Time - Start.Time;
}

internal static class Sessions
{
    private static PowerState Mode(Reading row) =>
        row.State == PowerState.OnBattery ? PowerState.Discharging : row.State;

    /// Input must be chronological. Return newest sessions first.
    public static List<Session> Analyze(IEnumerable<Reading> rows)
    {
        var result = new List<Session>();
        Reading? start = null, last = null;
        foreach (var row in rows)
        {
            var mode = Mode(row);
            if (start != null && last != null)
            {
                var elapsed = row.Time - last.Time;
                bool interrupted = row.BreakBefore || BatteryKey.Of(row) != BatteryKey.Of(last) ||
                    elapsed < TimeSpan.Zero || elapsed > TimeSpan.FromSeconds(90) ||
                    mode is PowerState.Unknown or PowerState.NoBattery;

                var state = Mode(start);
                if (interrupted || mode != state)
                {
                    // The first Full sample can be the only observation at 100%.
                    // Share a boundary timestamp, never a span of elapsed time.
                    var end = !interrupted && FitsDirection(state, last, row) ? row : last;
                    result.Add(new Session(state, start, end, false, interrupted));
                    start = null;
                }
            }

            if (mode is PowerState.Charging or PowerState.Discharging)
                start ??= row;
            last = row;
        }

        if (start != null && last != null)
            result.Add(new Session(Mode(start), start, last, true, false));
        result.Reverse();
        return result;
    }

    private static bool FitsDirection(PowerState state, Reading last, Reading next)
    {
        var change = (next.RemainingMWh - last.RemainingMWh) ?? (next.Percent - last.Percent);
        return state == PowerState.Charging ? change >= 0 : change <= 0;
    }

    public static TimeSpan? EstimateRemaining(Reading latest, Session? active)
    {
        var state = Mode(latest);
        if (state is not (PowerState.Charging or PowerState.Discharging))
            return null;

        bool charging = state == PowerState.Charging;
        // Windows reports runtime on battery, never time to full. Bound outliers
        // from unknown driver values and near-zero power at the end of a charge.
        const int maxSeconds = 7 * 24 * 60 * 60;
        if (!charging && latest.RemainingSeconds is > 0 and <= maxSeconds)
            return TimeSpan.FromSeconds(latest.RemainingSeconds.Value);

        if (latest.RemainingMWh is >= 0 && latest.RateMW is int rate &&
            (charging ? rate > 0 : rate < 0))
        {
            var energy = charging ? latest.FullMWh - latest.RemainingMWh : latest.RemainingMWh;
            var seconds = 3600.0 * energy / Math.Abs((double)rate);
            if (seconds is > 0 and <= maxSeconds)
                return TimeSpan.FromSeconds(seconds.Value);
        }

        // A single rounded percentage step is too noisy to extrapolate.
        if (active is { IsActive: true } && active.State == state && active.End == latest &&
            active.Duration.TotalMinutes >= 3 && active.Start.Percent is >= 0 and <= 100 &&
            latest.Percent is >= 0 and <= 100)
        {
            int current = latest.Percent.Value;
            int progress = (current - active.Start.Percent.Value) * (charging ? 1 : -1);
            if (progress >= 2)
            {
                var seconds = active.Duration.TotalSeconds * (charging ? 100 - current : current) / progress;
                if (seconds is > 0 and <= maxSeconds)
                    return TimeSpan.FromSeconds(seconds);
            }
        }
        return null;
    }
}
