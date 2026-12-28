using Volt.Core;



internal static class HistoryStoreTests
{
    static void Check(bool success, string description)
    {
        if (!success) throw new Exception(description);
    }

    public static void Run()
    {
        string directory = Path.Combine(Path.GetTempPath(), "Volt-" + Guid.NewGuid().ToString("N"));
        string database = Path.Combine(directory, "тест", "battería.sqlite");
        string csv = Path.Combine(directory, "out.csv");

        try
        {
            var t = new DateTimeOffset(2026, 12, 28, 23, 58, 0, TimeSpan.FromMinutes(345)).AddTicks(123);
            var first = new Reading(t, PowerState.Discharging, 50, 22222, 44000, 55000, -12500, 11300, 58,
                28.125, false, "Батарея ⚡🔋", "ACME, \"A\"", "Lion", 4500, true, true);
            var second = first with { Time = t.AddMinutes(1), FullMWh = 43999 };
            var third = first with { Time = t.AddMinutes(2), State = PowerState.Charging, FullMWh = 43998,
                Online = true, RateMW = 3455, Device = "=1+1", Manufacturer = "", Chemistry = null, IsEvent = true };
            var tie = third with { FullMWh = 43777 };
            var invalid = third with { Time = t.AddMinutes(3), FullMWh = 0 };
            var unknown = new Reading(t.AddMinutes(4), PowerState.Unknown);
            var west = new Reading(t.AddDays(1).ToOffset(TimeSpan.FromMinutes(-210)), PowerState.NoBattery);
            Reading[] expected = [first, second, third, tie, invalid, unknown, west];

            var store = new HistoryStore(database);
            using (store)
            {
                Check(store.Count() == 0 && !store.DailyCapacity().Any(), "new database");
                foreach (var r in new[] { first, unknown, third, west, invalid, tie, second }) store.Add(r);
                var rows = store.Load();
                Check(rows.SequenceEqual(expected), "round trip and stable order");
                Check(store.Stream().SequenceEqual(expected), "streamed chronological order");
                Check(store.Stream().First() == first, "short stream releases cursor");
                Check(store.Stream(second.Time, invalid.Time).SequenceEqual([second, third, tie]), "stream range");
                Check(rows.Select(r => r.Time.Offset).SequenceEqual(expected.Select(r => r.Time.Offset)), "offset retained");
                Check(store.Count() == 7 && store.Count(second.Time, invalid.Time) == 3, "total and filtered counts");
                Check(store.Page(1, 2).SequenceEqual([unknown, invalid]), "newest first");
                Check(store.Page(1, 2, second.Time, invalid.Time).SequenceEqual([third, second]), "filtered page");
                Check(store.Load(second.Time, invalid.Time).SequenceEqual([second, third, tie]), "inclusive/exclusive range");
                Check(store.Load(until: second.Time).Single() == first, "upper-only");
                Check(store.Load(west.Time).Single() == west, "lower-only");
                Check(store.DailyCapacity().SequenceEqual([second, tie]), "latest valid by captured day");
                File.WriteAllText(csv, "old content");
                store.ExportCsv(csv);
                var lines = File.ReadAllLines(csv);
                Check(lines.Length == 8 && lines[0].StartsWith("Timestamp,State"), "CSV count");
                Check(lines[1].StartsWith($"{t:O},Discharging,50,22222,44000,55000,80.00,-12500,11300,58,28.125,False,\"Батарея ⚡🔋\",\"ACME, \"\"A\"\"\""), "CSV quoting and locale");
                Check(lines[3].Contains("\"'=1+1\",\"\",,4500"), "device text treated as plain text in CSV");
                Check(lines[0].EndsWith(",IsEvent") && lines[3].EndsWith(",True") && lines[1].EndsWith(",False"), "event in CSV");
                try { store.ExportCsv(database); throw new Exception("overwrite database"); }
                catch (IOException) { }
                try { store.CheckExportPath(database + "-shm"); throw new Exception("overwrite shared memory"); }
                catch (IOException) { }
                Check(store.Count() == 7, "protected output");

                Check(store.DailyCapacity(second).All(x => x.Device == second.Device)
                    && store.DailyCapacity(second).Count == 1, "per battery capacity");
                store.ExportCsv(csv, second.Time, invalid.Time, r => r.State == PowerState.Charging);
                var filtered = File.ReadAllLines(csv);
                Check(filtered.Length == 3 && filtered.Skip(1).All(line => line.StartsWith($"{third.Time:O},Charging,")),
                    "CSV combines local time range and state");
                try { store.ExportCsv(csv, include: r => false); throw new Exception("empty CSV"); }
                catch (InvalidOperationException) { }
                Check(File.ReadAllLines(csv).SequenceEqual(filtered), "empty CSV does not replace existing file");
            }
            store.Dispose();
            try { store.Add(first); throw new Exception("write after close"); }
            catch (ObjectDisposedException) { }
            try { store.Load(); throw new Exception("read after close"); }
            catch (ObjectDisposedException) { }

            using var reopened = new HistoryStore(database);
            Check(reopened.Load().SequenceEqual(expected), "persistence");
            Parallel.Invoke(
                () => { for (int i = 1; i <= 50; i++) reopened.Add(first with { Time = t.AddDays(i) }); },
                () => { for (int i = 0; i < 10; i++) reopened.ExportCsv(csv); },
                () => { for (int i = 0; i < 50; i++) Check(reopened.Page(0, 3).Count == 3, "concurrent page"); });
            Check(reopened.Count() == 57 && reopened.DailyCapacity().Count == 51, "concurrent recording");
            string exported = File.ReadAllText(csv);
            reopened.Clear();
            Check(reopened.Count() == 0 && !reopened.Stream().Any() && !reopened.DailyCapacity().Any(),
                "clear raw and derived history");
            Check(File.ReadAllText(csv) == exported, "clear never removes previous exports");
            reopened.Add(west);
            reopened.Dispose();
            using var afterClear = new HistoryStore(database);
            Check(afterClear.Stream().Single() == west, "only new rows survive reopening after clear");
            Console.WriteLine("HistoryStore tests passed");
        }
        finally
        {
            if (Directory.Exists(directory)) Directory.Delete(directory, recursive: true);
        }
    }
}
