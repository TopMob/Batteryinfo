using System.Text;

namespace Volt.Core;

internal static class CsvExporter
{
    public static void Write(string target, IEnumerable<Reading> readings)
    {
        using var rows = readings.GetEnumerator();
        if (!rows.MoveNext())
            throw new InvalidOperationException("За выбранный период нет записей, соответствующих фильтру.");

        // Write alongside the destination so a failed export preserves any existing file.
        string temporary = Path.Combine(Path.GetDirectoryName(target)!, Path.GetRandomFileName());
        var output = new FileStream(temporary, FileMode.CreateNew, FileAccess.Write, FileShare.None);
        try
        {
            using (output)
            using (var csv = new StreamWriter(output, new UTF8Encoding(true), 32768, leaveOpen: true))
            {
                csv.WriteLine("Timestamp,State,Percent,Remaining_mWh,Full_mWh,Design_mWh,Health_percent," +
                    "Rate_mW,Voltage_mV,Cycles,Temperature_C,Online,Device,Manufacturer,Chemistry," +
                    "Remaining_seconds,Critical,BreakBefore,IsEvent");
                do
                {
                    var r = rows.Current;
                    csv.WriteLine(FormattableString.Invariant(
                        $"{r.Time:O},{r.State},{r.Percent},{r.RemainingMWh},{r.FullMWh},{r.DesignMWh},{r.Health:F2},{r.RateMW},{r.VoltageMV},{r.Cycles},{r.TemperatureC},{r.Online},{Quote(r.Device)},{Quote(r.Manufacturer)},{Quote(r.Chemistry)},{r.RemainingSeconds},{r.Critical},{r.BreakBefore},{r.IsEvent}"));
                }
                while (rows.MoveNext());
            }
            File.Move(temporary, target, overwrite: true);
        }
        catch
        {
            File.Delete(temporary);
            throw;
        }
    }

    // Treat vendor-provided values as plain text in spreadsheet programs.
    private static string Quote(string? value)
    {
        if (value is null) return "";
        var trimmed = value.AsSpan().TrimStart();
        if (!trimmed.IsEmpty && trimmed[0] is '=' or '+' or '-' or '@')
            value = "'" + value;
        return "\"" + value.Replace("\"", "\"\"") + "\"";
    }
}
