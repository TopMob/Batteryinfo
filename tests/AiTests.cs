using System.Text;
using Volt.Core;
using static Volt.Core.PowerState;

internal static class AiTests
{
    private static void Check(bool success, string scenario)
    {
        if (!success) throw new Exception($"AI report test failed: {scenario}");
    }

    public static void Run()
    {
        var directory = Directory.CreateTempSubdirectory("Volt-AiReport-");
        var path = Path.Combine(directory.FullName, "Отчёт.txt");
        try
        {
            var start = new DateTimeOffset(2026, 12, 31, 23, 58, 0, TimeSpan.FromMinutes(330));
            var a = new Reading(start, Discharging, 80, 32000, 40000, 50000, -8000, 11500,
                58, 29.45, false, "Pack|A", "Компания\r\nMaker", "Li-I", 7200, false, true);
            var b = a with { Time = start.AddSeconds(60), Percent = 79, RemainingMWh = 31600, BreakBefore = false };
            var c = b with { Time = start.AddSeconds(75), State = PluggedIn, Online = true, RateMW = 0 };
            var d = b with { Time = start.AddSeconds(90), FullMWh = 39000, Cycles = 59, IsEvent = true };
            var e = d with { Time = start.AddSeconds(150), Percent = 78, RemainingMWh = 30420 };

            int calls = 0;
            IEnumerable<Reading> Once()
            {
                if (++calls != 1) throw new InvalidOperationException("Second enumeration");
                foreach (var r in new[] { a, b, c, d, e }) yield return r;
            }
            AiReport.Write(path, Once(), "Два дня", "Только разрядка", r => r.State == Discharging);
            var text = File.ReadAllText(path, new UTF8Encoding(false, true));
            Check(text.Contains("Два дня") && text.Contains("Только разрядка") && text.Contains("4 из 5"),
                "selected range, filter and count");
            Check(text.Contains("Разрядка — 120 с") && text.Contains("Разрывов между строками 1") &&
                text.Contains("|gap") && !text.Contains("23:59:15"), "no joining across short filtered gaps");
            Check(text.Contains("1|Pack/A|Компания Maker|Li-I|50000|4|") &&
                text.Contains("|40000|39000|-1000|80|78|-2"), "metadata escaping and capacity change");
            Check(text.Contains("1|1|40000|80|58") && text.Contains("2|1|39000|78|59"),
                "new capacity and cycle profile");
            var data = text.Split("critical|event|gap")[1].Trim().Split('\n').Select(x => x.Trim()).ToArray();
            Check(data.Length == 4 && data.All(row => row.Split('|').Length == 13), "complete table");
            Check(data[0] == "2026-12-31T23:58:00+05:30|1|D|80|32000|-8000|11500|29.45|0|7200|0|0|R" &&
                data[2].EndsWith("|1|F") && data[3].StartsWith("2027-01-01T00:00:30+05:30|2|"),
                "ISO local timestamps, invariant units, signed power, explicit restarts and filters");

            var charge = b with { State = Charging, Percent = 98, RateMW = 4500 };
            var full = charge with { State = Full, Time = start.AddSeconds(120), Percent = 100, RemainingMWh = 40000 };
            AiReport.Write(path, [charge, full, new Reading(start.AddSeconds(600), NoBattery)], "Всё", "Все");
            text = File.ReadAllText(path);
            Check(text.Contains("Зарядка — 60 с") && text.Contains("|60|98|100|31600|40000|switch"),
                "charged endpoint");
            Check(text.Contains("|N|-|-|-|-|-|-|-|0|0|TB"), "missing values and identity gap");

            AiReport.Write(path, [a], "День", "Все");
            text = File.ReadAllText(path);
            Check(text.Contains("|40000|40000|-|80|80|-"), "no false trend from single observation");
            try
            {
                AiReport.Write(path, [a], "День", "Зарядка", r => r.State == Charging);
                throw new Exception("Empty selection must fail");
            }
            catch (InvalidOperationException ex) when (ex.Message.Contains("нет записей")) { }
            Check(File.ReadAllText(path) == text && directory.GetFiles().Length == 1, "preserve on empty selection");
            try
            {
                AiReport.Write(path, [a, b], "День", "Все", r =>
                    r == a ? true : throw new IOException("test failure"));
                throw new Exception("Failure was lost");
            }
            catch (IOException ex) when (ex.Message == "test failure") { }
            Check(File.ReadAllText(path) == text && directory.GetFiles().Length == 1, "cleanup on failure");
        }
        finally
        {
            File.Delete(path);
            directory.Delete();
        }
    }
}
