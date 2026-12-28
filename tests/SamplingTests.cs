using Volt.Core;

internal static class SamplingTests
{
    private static void Check(bool success, string scenario)
    {
        if (!success) throw new Exception("Sampling test failed: " + scenario);
    }

    public static void Run()
    {
        var clock = DateTimeOffset.UtcNow;
        var drain = new Reading(clock, PowerState.Discharging, 68, RateMW: -8500, Online: false);
        var charge = drain with { State = PowerState.Charging, Online = true, RateMW = 7000 };
        var full = charge with { State = PowerState.Full, Percent = 100, RateMW = 0 };
        var plan = new SamplingPlan();
        (Reading Reading, bool Save) See(long ms, Reading r) =>
            plan.Observe(ms, r with { Time = clock.AddMilliseconds(ms) });

        plan.Reset(0);
        var first = See(0, drain);
        Check(first.Save && first.Reading.BreakBefore && !first.Reading.IsEvent && plan.Due == 15000, "initial sample");
        Check(!See(15000, drain with { RateMW = -9999 }).Save, "power noise is preview only");
        Check(!See(30000, drain).Save && !See(45000, drain).Save, "no preview writes");
        Check(See(60000, drain).Save && plan.Due == 90000, "stable for one minute");
        Check(!See(90000, drain with { Percent = 67 }).Save && plan.Due == 105000, "faster after progress");
        See(105000, drain with { Percent = 67 });
        Check(See(120000, drain).Save, "regular cadence unchanged");

        plan.Reset(0);
        See(0, full);
        Check(plan.Due == 60000, "idle AC");
        for (int i = 0; i < 50; i++) plan.Signal(10000+i);
        Check(plan.Due == 10350, "notification burst");
        var unplug = See(plan.Due, drain);
        Check(unplug.Save && unplug.Reading.IsEvent && !unplug.Reading.BreakBefore, "unplug");
        Check(plan.Due == 15350 && !See(plan.Due, drain).Save, "verify contact without duplicating");
        plan.Signal(18000);
        Check(!See(plan.Due, drain).Save, "unchanged notification");
        Check(plan.Due == 23350 && !See(plan.Due, drain).Save, "confirm unchanged notification");
        plan.Signal(25000);
        var plug = See(plan.Due, charge);
        Check(plug.Save && plug.Reading.IsEvent && (plug.Reading.Time-unplug.Reading.Time).TotalSeconds == 15, "short discharge");
        Check(See(60000, charge).Save && plan.Due == 75000, "unaltered deadline");

        plan.Reset(0);
        See(0, drain);
        plan.Signal(57500);
        Check(See(57850, charge).Save && plan.Due == 62850, "merge near minute");
        while (plan.Due < 120000) Check(!See(plan.Due, charge).Save, "no second row near minute");
        Check(plan.Due == 120000 && See(120000, charge).Save, "anchor retained");

        plan.Reset(0);
        See(0, drain with { Percent = 11 });
        Check(See(15000, drain with { Percent = 10 }).Reading.IsEvent && plan.Due == 25000, "10% threshold");
        Check(!See(25000, drain with { Percent = 9 }).Save, "single percentage step");
        Check(See(35000, drain with { Percent = 5 }).Save, "5% threshold");
        Check(See(45000, drain with { Percent = 5, Critical = true }).Save, "critical");
        plan.Reset(0);
        See(0, charge with { Percent = 99 });
        Check(plan.Due == 10000 && See(10000, charge with { Percent = 100 }).Reading.IsEvent, "charge endpoint");
        Check(See(20000, full).Reading.IsEvent, "charging ended");
        Check(See(590000, full).Save && plan.Due == 600000, "skip missed minutes");
        plan.Failed(590001);
        Check(plan.Due == 605001 && See(plan.Due, full).Reading.BreakBefore, "retry after failure");
        plan.Reset(610000,true);
        plan.Signal(611000);
        Check(plan.Due == 670000 && See(plan.Due, full).Reading.BreakBefore, "clear and delayed restart");

        // Exactly 1,440 writes over a day, even with faster checks.
        foreach (var r in new[] {full, drain, drain with { Percent = 7 }})
        {
            plan.Reset(0);
            int reads = 0, writes = 0;
            while (plan.Due < 86_400_000)
            {
                long time = plan.Due;
                if (See(time, r).Save) { Check(time == writes * 60000L, "write alignment"); writes++; }
                if (++reads > 10000 || plan.Due <= time) throw new Exception("Timer loop");
            }
            Check(writes == 1440 && reads == (r == full ? 1440 : r == drain ? 2882 : 8640), "24h cadence");
        }
        CheckNotifications();
        Console.WriteLine("Adaptive scheduling tests passed");
    }

    private static void CheckNotifications()
    {
        using var wake = new AutoResetEvent(false);
        int reads = 0, previews = 0;
        var stored = new List<Reading>();
        using var timer = new Recorder(stored.Add, () => new Reading(DateTimeOffset.Now,
            ++reads == 1 ? PowerState.Full : PowerState.Discharging, 99));
        timer.Updated += (_, _) => wake.Set();
        timer.Preview += _ => { previews++; wake.Set(); };
        timer.Start();
        Check(wake.WaitOne(3000), "initial poll");
        for (int i = 0; i < 100; i++) timer.PowerChanged();
        Check(wake.WaitOne(3000), "power notification");
        timer.PowerChanged();
        Check(wake.WaitOne(3000), "preview");
        timer.Suspend();
        timer.PowerChanged();
        Check(!wake.WaitOne(450), "notification while suspended");
        Check(stored.Count == 2 && stored[1].IsEvent && reads == 3 && previews == 1,
            "100 signals merged, unchanged preview kept out of history");
    }
}
