using System.Globalization;
using System.Text;

namespace Volt.Core;

internal static class AiReport
{
    private static readonly UTF8Encoding Utf8 = new(false);
    private static readonly CultureInfo Invariant = CultureInfo.InvariantCulture;

    public static void Write(string path, IEnumerable<Reading> rows, string period, string filter,
        Func<Reading, bool>? include = null)
    {
        string target = Path.GetFullPath(path);
        string directory = Path.GetDirectoryName(target)!;
        string Scratch() => Path.Combine(directory, Path.GetRandomFileName());

        // Read a single snapshot. Spool the large minute table while computing
        // the summary, so the finished file can start with the interpretation.
        using var table = new FileStream(Scratch(), FileMode.CreateNew, FileAccess.ReadWrite,
            FileShare.None, 65536, FileOptions.DeleteOnClose | FileOptions.SequentialScan);
        var selection = new Selection();
        List<Session> sessions;
        using (var data = new StreamWriter(table, Utf8, 65536, leaveOpen: true))
            sessions = Sessions.Analyze(selection.Select(rows, include, data));

        string temp = Scratch();
        var output = new FileStream(temp, FileMode.CreateNew, FileAccess.Write, FileShare.None);
        try
        {
            using (output)
            {
                using (var header = new StreamWriter(output, Utf8, 16384, leaveOpen: true))
                    selection.Describe(header, period, filter, sessions);
                table.Position = 0;
                table.CopyTo(output);
            }
            File.Move(temp, target, overwrite: true);
        }
        catch
        {
            File.Delete(temp);
            throw;
        }
    }

    private readonly record struct Profile(int BatteryId, int? Full, double? Health, int? Cycles);

    private sealed class Capacity(int id)
    {
        public int Id => id;
        public readonly Extremes Records = new();
        public Reading? First, Last;
        public int Count;
    }

    private sealed class Selection
    {
        private readonly Dictionary<BatteryKey, Capacity> batteries = new();
        private readonly Dictionary<Profile, int> profiles = new();
        private int total, count, breaks;
        private Reading? first, last;
        private bool skipped;

        public IEnumerable<Reading> Select(IEnumerable<Reading> rows, Func<Reading, bool>? include, TextWriter table)
        {
            foreach (var r in rows)
            {
                total++;
                if (include != null && !include(r))
                {
                    skipped = true;
                    continue;
                }

                var battery = BatteryKey.Of(r);
                if (!batteries.TryGetValue(battery, out var capacity))
                    batteries.Add(battery, capacity = new Capacity(batteries.Count + 1));
                capacity.Records.Add(r);
                if (r.FullMWh > 0)
                {
                    capacity.First ??= r;
                    capacity.Last = r;
                    capacity.Count++;
                }
                var profile = new Profile(capacity.Id, r.FullMWh, r.Health, r.Cycles);
                if (!profiles.TryGetValue(profile, out int id))
                    profiles.Add(profile, id = profiles.Count + 1);

                string gap = r.BreakBefore ? "R" : "";
                if (skipped) gap += "F";
                if (last != null)
                {
                    if ((r.Time - last.Time).TotalSeconds is > 90 or < 0) gap += "T";
                    if (battery != BatteryKey.Of(last)) gap += "B";
                    if (gap.Length != 0) breaks++;
                }
                first ??= r;
                last = r;
                count++;
                skipped = false;
                table.WriteLine($"{Stamp(r)}|{id}|{Code(r.State)}|{N(r.Percent)}|{N(r.RemainingMWh)}|" +
                    $"{N(r.RateMW)}|{N(r.VoltageMV)}|{Decimal(r.TemperatureC)}|{Flag(r.Online)}|" +
                    $"{N(r.RemainingSeconds)}|{Flag(r.Critical)}|{Flag(r.IsEvent)}|{(gap.Length == 0 ? "0" : gap)}");
                yield return gap.Length != 0 ? r with { BreakBefore = true } : r;
            }
            if (count == 0)
                throw new InvalidOperationException("За выбранный период с этим фильтром нет записей.");
        }

        public void Describe(TextWriter output, string period, string filter, List<Session> sessions)
        {
            output.WriteLine("Volt — журнал батареи ноутбука под Windows");
            output.WriteLine("Цель анализа — оценить длительность работы от батареи и зарядки, проследить изменения ёмкости.");
            output.WriteLine($"Период — {Text(period)}. Фильтр — {Text(filter)}.");
            output.WriteLine($"В выборке {count} из {total} записей. Первая {Stamp(first)}, последняя {Stamp(last)}. Разрывов между строками {breaks}.");
            output.WriteLine("""
                Плановый шаг 60 с во время работы программы. Время местное с UTC-смещением, точность до секунды.
                При изменениях возможны дополнительные замеры. Считай длительность по времени строк, среднюю мощность взвешивай по длительности.
                Промежуточные опросы без значимого события не сохраняются. Рекорды относятся только к сохранённым замерам.
                Длительности округлены до секунд. Пропуски, сон и исключённые строки не заполнялись.
                Таблицы разделены символом |. Десятичный знак — точка. Отдельный «-» означает отсутствие данных, 0 — ноль.
                C — зарядка, D — разрядка, B — работа от батареи без явного статуса разряда, P — сеть без зарядки,
                F — полный заряд от сети, N — нет батареи, U — неизвестно. Для подсчёта времени B объединён с D.

                [Наблюдаемые интервалы]
                Это фрагменты в пределах выборки. Их сумма не даёт времени полного цикла. Одна точка не измеряет длительность.
                При смене режима следующий замер может завершать предыдущий интервал, если направление изменения совпадает.
                В поле end_reason код switch означает смену режима, gap — разрыв или потерю показаний, limit — конец выборки.
                """);
            DescribeMode(output, sessions, PowerState.Discharging, "Разрядка");
            DescribeMode(output, sessions, PowerState.Charging, "Зарядка");
            output.WriteLine("battery|state|start|end|duration_s|from_pct|to_pct|from_mWh|to_mWh|end_reason");
            sessions.Reverse();
            foreach (var s in sessions)
            {
                var reason = s.Interrupted ? "gap" : s.IsActive ? (skipped ? "gap" : "limit") : "switch";
                output.WriteLine($"{batteries[BatteryKey.Of(s.Start)].Id}|{Code(s.State)}|{Stamp(s.Start)}|{Stamp(s.End)}|" +
                    $"{Seconds(s.Duration)}|{N(s.Start.Percent)}|{N(s.End.Percent)}|{N(s.Start.RemainingMWh)}|{N(s.End.RemainingMWh)}|{reason}");
            }

            output.WriteLine("""

                [Батареи и изменение ёмкости]
                battery — группа по модели, производителю, химии и заводской ёмкости design_mWh. Одинаковые батареи неразличимы.
                Если батарей несколько, система может передать суммарные значения. mWh — милливатт-часы.
                full_mWh — доступная ёмкость при полном заряде по данным контроллера. health_pct = 100 × full_mWh / design_mWh.
                Сравниваются первое и последнее известные значения full_mWh. delta_pp — изменение health_pct в процентных пунктах.
                Колебания оценки контроллера сами по себе не доказывают износ. Один замер не показывает динамику.
                battery|model|maker|chemistry|design_mWh|samples|first|last|first_full_mWh|last_full_mWh|delta_mWh|first_health_pct|last_health_pct|delta_pp
                """);
            foreach (var (b, c) in batteries)
            {
                var a = c.First;
                var z = c.Last;
                output.WriteLine($"{c.Id}|{Text(b.Name)}|{Text(b.Maker)}|{Text(b.Chemistry)}|{N(b.Design)}|{c.Count}|" +
                    $"{Stamp(a)}|{Stamp(z)}|{N(a?.FullMWh)}|{N(z?.FullMWh)}|{N(c.Count > 1 ? z?.FullMWh - a?.FullMWh : null)}|" +
                    $"{Decimal(a?.Health)}|{Decimal(z?.Health)}|{Decimal(c.Count > 1 ? z?.Health - a?.Health : null)}");
            }
            output.WriteLine("""

                [Минимум и максимум за выбранный период с учётом фильтра]
                Для каждого показателя указано время первого достижения минимума и максимума среди сохранённых замеров.
                pct — заряд в процентах, remaining_mWh — запас энергии, full_mWh — оценка ёмкости при полном заряде.
                battery|metric|min_value|min_time|max_value|max_time
                """);
            foreach (var c in batteries.Values)
            {
                var e = c.Records;
                output.WriteLine($"{c.Id}|pct|{N(e.MinPercent?.Percent)}|{Stamp(e.MinPercent)}|{N(e.MaxPercent?.Percent)}|{Stamp(e.MaxPercent)}");
                output.WriteLine($"{c.Id}|remaining_mWh|{N(e.MinEnergy?.RemainingMWh)}|{Stamp(e.MinEnergy)}|{N(e.MaxEnergy?.RemainingMWh)}|{Stamp(e.MaxEnergy)}");
                output.WriteLine($"{c.Id}|full_mWh|{N(e.MinFull?.FullMWh)}|{Stamp(e.MinFull)}|{N(e.MaxFull?.FullMWh)}|{Stamp(e.MaxFull)}");
            }
            output.WriteLine("""

                [Профили]
                profile связывает замер с батареей и характеристиками на момент записи. cycles — счётчик циклов контроллера.
                wear_pct — оценка износа в процентах от заводской ёмкости, max(0, 100 − health_pct).
                profile|battery|full_mWh|health_pct|cycles|wear_pct
                """);
            foreach (var (p, id) in profiles)
            {
                double? wear = p.Health is double health ? Math.Max(0, 100 - health) : null;
                output.WriteLine($"{id}|{p.BatteryId}|{N(p.Full)}|{Decimal(p.Health)}|{N(p.Cycles)}|{Decimal(wear)}");
            }
            output.WriteLine("""

                [Замеры по времени]
                pct — заряд в процентах по данным Windows или контроллера. remaining_mWh — запас энергии.
                power_mW — мощность батареи в мВт, плюс при зарядке, минус при разряде. voltage_mV — мВ, temp_C — °C.
                ac — питание от сети, critical — флаг критического заряда (1 да, 0 нет). runtime_s — прогноз остатка работы в секундах.
                gap — разрыв перед замером. 0 нет, R перезапуск или возобновление записи, F отбор, T пауза свыше 90 с или откат часов, B смена группы. Коды могут сочетаться.
                event — смена питания, режима, батареи, критического статуса или достижение порога заряда (1 да, 0 обычная запись). Событие может совпасть с минутной записью.
                time|profile|state|pct|remaining_mWh|power_mW|voltage_mV|temp_C|ac|runtime_s|critical|event|gap
                """);
        }

        private static void DescribeMode(TextWriter output, List<Session> sessions, PowerState state, string label)
        {
            int measured = 0, singles = 0;
            var duration = TimeSpan.Zero;
            foreach (var s in sessions)
            {
                if (s.State != state) continue;
                if (s.Duration == TimeSpan.Zero) singles++;
                else measured++;
                duration += s.Duration;
            }
            string total = measured > 0 ? $"{Seconds(duration)} с" : "недостаточно данных";
            if (duration.TotalMinutes >= 1)
                total += $" ({(int)duration.TotalHours} ч {duration.Minutes} мин {duration.Seconds} с)";
            output.WriteLine($"{label} — {total}. Измеренных интервалов {measured}, одиночных точек {singles}.");
        }
    }

    private static string Text(string? text) => string.IsNullOrWhiteSpace(text) ? "-" :
        text.ReplaceLineEndings(" ").Replace('|', '/').Replace('\t', ' ').Trim();
    private static string Stamp(Reading? r) => r?.Time.ToString("yyyy-MM-dd'T'HH:mm:sszzz", Invariant) ?? "-";
    private static string N(int? n) => n?.ToString(Invariant) ?? "-";
    private static string Decimal(double? n) => n?.ToString("0.##", Invariant) ?? "-";
    private static string Flag(bool? value) => value.HasValue ? (value.Value ? "1" : "0") : "-";
    private static string Seconds(TimeSpan duration) => duration.TotalSeconds.ToString("0", Invariant);
    private static char Code(PowerState state) => state switch
    {
        PowerState.Charging => 'C', PowerState.Discharging => 'D', PowerState.OnBattery => 'B',
        PowerState.PluggedIn => 'P', PowerState.Full => 'F', PowerState.NoBattery => 'N', _ => 'U'
    };
}
