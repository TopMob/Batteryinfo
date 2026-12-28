namespace Volt.Core;

/// All deadlines are monotonic milliseconds. The history clock is independent
/// of sensor checks. Only one timer is needed, even for an early power event.
internal sealed class SamplingPlan(long period = 60_000)
{
    private long nextWrite, nextRead, unchangedSince;
    private long notification = long.MaxValue;
    private Reading? previous;
    private bool discontinuity = true;

    public long Due => Math.Min(nextWrite, Math.Min(nextRead, notification));

    public void Reset(long now, bool delayFirst = false)
    {
        previous = null;
        discontinuity = true;
        notification = long.MaxValue;
        nextWrite = nextRead = delayFirst ? now + period : now;
    }

    // Merge Windows broadcasts from the same plug/unplug operation. Keep
    // the first deadline so repeated notifications cannot postpone the read.
    public void Signal(long now)
    {
        if (previous == null) return; // Starting, suspended, retrying or cleared.
        notification = Math.Min(notification, now + 350);
    }

    public void Failed(long now)
    {
        Reset(now);
        nextWrite = nextRead = now + Math.Min(period, 15_000);
    }

    public (Reading Reading, bool Save) Observe(long now, Reading raw)
    {
        bool change = previous != null && Significant(previous, raw);
        bool verify = previous != null && (previous.Online != raw.Online ||
            previous.State != raw.State || notification <= now);
        if (previous == null || change || previous.Percent != raw.Percent) unchangedSince = now;

        bool scheduled = now >= nextWrite;
        // A transition just before a planned measurement covers both.
        if (scheduled || change && nextWrite - now <= Math.Min(3000, period / 10))
        {
            if (scheduled) nextWrite += ((now - nextWrite) / period + 1) * period;
            else nextWrite += period;
        }

        bool save = change || scheduled;
        var reading = raw with { BreakBefore = discontinuity && save, IsEvent = change };
        if (save) discontinuity = false;
        int delay = IntervalSeconds(raw, now - unchangedSince);
        if (verify) delay = Math.Min(delay, 5);
        // Prefer a single wake-up when a read would land next to a write.
        nextRead = now + delay * 1000L;
        if (Math.Abs(nextRead - nextWrite) < 2000) nextRead = nextWrite;
        previous = reading;
        if (notification <= now || change) notification = long.MaxValue;
        return (reading, save);
    }

    private static int IntervalSeconds(Reading r, long stableMs) => r.State switch
    {
        PowerState.PluggedIn or PowerState.Full or PowerState.NoBattery => 60,
        _ when r.Critical => 10,
        PowerState.Discharging or PowerState.OnBattery when r.Percent <= 10 => 10,
        _ when stableMs >= 60_000 => 30,
        PowerState.Charging when r.Percent >= 95 => 10,
        _ => 15
    };

    private static bool Significant(Reading a, Reading b)
    {
        if (a.State != b.State || a.Online != b.Online || a.Critical != b.Critical ||
            BatteryKey.Of(a) != BatteryKey.Of(b)) return true;

        // Small fluctuations in power, voltage or temperature are not events.
        if (a.Percent is not int old || b.Percent is not int current) return false;
        return b.State switch
        {
            PowerState.Discharging or PowerState.OnBattery =>
                (old > 10 && current <= 10) || (old > 5 && current <= 5),
            PowerState.Charging => old < 100 && current == 100,
            _ => false
        };
    }
}
