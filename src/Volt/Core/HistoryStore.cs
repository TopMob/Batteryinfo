using System.Runtime.InteropServices;

namespace Volt.Core;

/// One writer and independent, short-lived readers. WAL lets an export stream a
/// consistent snapshot without holding the recording lock or buffering all rows.
internal sealed class HistoryStore : IDisposable
{
    private const string Columns = """
        utc_ticks, offset_minutes, state, percent, remaining_mwh, full_mwh, design_mwh,
        rate_mw, voltage_mv, cycles, temperature_c, online, device, manufacturer,
        chemistry, remaining_seconds, critical, break_before, is_event
        """;
    private readonly string _path;
    private readonly Connection _writer;
    private readonly object _gate = new();
    private bool _disposed;

    public HistoryStore(string path)
    {
        _path = Path.GetFullPath(path);
        Directory.CreateDirectory(Path.GetDirectoryName(_path)!);
        _writer = new Connection(_path, readOnly: false);
        try
        {
            long version = _writer.Scalar("PRAGMA user_version");
            if (version > 1)
                throw new InvalidDataException("Для открытия истории нужна более новая версия Volt.");
            _writer.Execute("PRAGMA journal_mode = WAL");
            if (version == 0)
            {
                _writer.Execute("BEGIN IMMEDIATE");
                _writer.Execute("""
                    CREATE TABLE IF NOT EXISTS readings (
                        id INTEGER PRIMARY KEY,
                        utc_ticks INTEGER NOT NULL, offset_minutes INTEGER NOT NULL,
                        local_day INTEGER NOT NULL, state TEXT NOT NULL, percent INTEGER,
                        remaining_mwh INTEGER, full_mwh INTEGER, design_mwh INTEGER,
                        rate_mw INTEGER, voltage_mv INTEGER, cycles INTEGER, temperature_c REAL,
                        online INTEGER, device TEXT, manufacturer TEXT, chemistry TEXT,
                        remaining_seconds INTEGER, critical INTEGER NOT NULL, break_before INTEGER NOT NULL,
                        is_event INTEGER NOT NULL DEFAULT 0
                    )
                    """);
                _writer.Execute("CREATE INDEX IF NOT EXISTS by_time ON readings(utc_ticks)");
                _writer.Execute("""
                    CREATE INDEX IF NOT EXISTS by_day ON readings(local_day, utc_ticks DESC, id DESC)
                    WHERE full_mwh > 0
                    """);
                _writer.Execute("PRAGMA user_version = 1");
                _writer.Execute("COMMIT");
            }
            // Additive and backward compatible. Earlier writers name their
            // columns explicitly and existing minute samples default to 0.
            if (_writer.Scalar("SELECT COUNT(*) FROM pragma_table_info('readings') WHERE name='is_event'") == 0)
                _writer.Execute("ALTER TABLE readings ADD COLUMN is_event INTEGER NOT NULL DEFAULT 0");
        }
        catch
        {
            _writer.Dispose();
            throw;
        }
    }

    public void Add(Reading reading)
    {
        DateTimeOffset t = reading.Time;
        int day = t.Year * 10000 + t.Month * 100 + t.Day;
        lock (_gate)
        {
            ObjectDisposedException.ThrowIf(_disposed, this);
            _writer.Execute($"""
                INSERT INTO readings ({Columns}, local_day)
                VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                """,
                t.UtcTicks, (int)t.Offset.TotalMinutes, reading.State.ToString(), reading.Percent,
                reading.RemainingMWh, reading.FullMWh, reading.DesignMWh, reading.RateMW,
                reading.VoltageMV, reading.Cycles, reading.TemperatureC, reading.Online,
                reading.Device, reading.Manufacturer, reading.Chemistry, reading.RemainingSeconds,
                reading.Critical, reading.BreakBefore, reading.IsEvent, day);
        }
    }

    public void Clear()
    {
        lock (_gate)
        {
            ObjectDisposedException.ThrowIf(_disposed, this);
            _writer.Execute("DELETE FROM readings");
            // The single DELETE has already committed. A busy reader or insufficient
            // disk space for compaction must not make the UI report failed deletion.
            try
            {
                _writer.Execute("VACUUM");
                _writer.Execute("PRAGMA wal_checkpoint(TRUNCATE)");
            }
            catch (IOException error)
            {
                System.Diagnostics.Trace.TraceWarning("History compaction: {0}", error.Message);
            }
        }
    }

    public List<Reading> Load(DateTimeOffset? from = null, DateTimeOffset? until = null) =>
        Stream(from, until).ToList();

    public IEnumerable<Reading> Stream(DateTimeOffset? from = null, DateTimeOffset? until = null) =>
        Query("WHERE utc_ticks >= ? AND utc_ticks < ? ORDER BY utc_ticks, id",
            from?.UtcTicks ?? 0L, until?.UtcTicks ?? long.MaxValue);

    public List<Reading> Page(int offset, int limit, DateTimeOffset? from = null, DateTimeOffset? until = null)
    {
        ArgumentOutOfRangeException.ThrowIfNegative(offset);
        ArgumentOutOfRangeException.ThrowIfNegative(limit);
        return Query("WHERE utc_ticks >= ? AND utc_ticks < ? ORDER BY utc_ticks DESC, id DESC LIMIT ? OFFSET ?",
            from?.UtcTicks ?? 0L, until?.UtcTicks ?? long.MaxValue, limit, offset).ToList();
    }

    public int Count(DateTimeOffset? from = null, DateTimeOffset? until = null)
    {
        using var db = Reader();
        if (from is null && until is null)
            return checked((int)db.Scalar("SELECT count(*) FROM readings"));
        return checked((int)db.Scalar("SELECT count(*) FROM readings WHERE utc_ticks >= ? AND utc_ticks < ?",
            from?.UtcTicks ?? 0L, until?.UtcTicks ?? long.MaxValue));
    }

    // Use the local day at capture, even if Windows has since changed time zone.
    // Resolve ties deterministically when two observations share a timestamp.
    public List<Reading> DailyCapacity(Reading? current = null) => Query("""
        WHERE id IN (
            SELECT (SELECT id FROM readings AS r
                    WHERE r.local_day = days.local_day AND r.full_mwh > 0
                      AND (? = 1 OR (r.device IS ? AND r.manufacturer IS ? AND r.chemistry IS ? AND r.design_mwh IS ?))
                    ORDER BY r.utc_ticks DESC, r.id DESC LIMIT 1)
            FROM (SELECT DISTINCT local_day FROM readings WHERE full_mwh > 0) AS days
        )
        ORDER BY local_day
        """, current == null, current?.Device, current?.Manufacturer, current?.Chemistry, current?.DesignMWh).ToList();

    public void ExportCsv(string path, DateTimeOffset? from = null, DateTimeOffset? until = null,
        Func<Reading, bool>? include = null)
    {
        string target = Path.GetFullPath(path);
        CheckExportPath(target);
        var readings = Stream(from, until);
        CsvExporter.Write(target, include is null ? readings : readings.Where(include));
    }

    internal void CheckExportPath(string path)
    {
        string target = Path.GetFullPath(path).TrimEnd(' ', '.');
        foreach (var suffix in new[] { "", "-wal", "-shm", "-journal" })
            if (string.Equals(target, _path + suffix, StringComparison.OrdinalIgnoreCase))
                throw new IOException("Нельзя перезаписать базу истории Volt. Выберите другой файл.");
    }

    private IEnumerable<Reading> Query(string clause, params object?[] parameters)
    {
        using var db = Reader();
        using var rows = new Statement(db, $"SELECT {Columns} FROM readings {clause}", parameters);
        foreach (var reading in rows.Readings()) yield return reading;
    }

    private Connection Reader()
    {
        lock (_gate)
        {
            ObjectDisposedException.ThrowIf(_disposed, this);
            return new Connection(_path, readOnly: true);
        }
    }

    public void Dispose()
    {
        lock (_gate)
        {
            if (_disposed) return;
            _disposed = true;
            _writer.Dispose();
        }
    }

    // Windows ships this SQLite API. Keep the native handles and SQL bindings
    // confined to this file so the rest of the app only handles Reading objects.
    private sealed class Connection : IDisposable
    {
        public readonly nint Handle;

        public Connection(string path, bool readOnly)
        {
            const int read = 1, write = 2, create = 4;
            try
            {
                Check(sqlite3_open_v2(path, out Handle, readOnly ? read : write | create, 0));
                Check(sqlite3_busy_timeout(Handle, 3000));
            }
            catch
            {
                Dispose();
                throw;
            }
        }

        public void Check(int result)
        {
            if (result == 0) return;
            string? detail = Handle == 0 ? null : Marshal.PtrToStringUTF8(sqlite3_errmsg(Handle));
            throw new IOException($"Ошибка SQLite ({result}). {detail ?? "Не удалось открыть историю."}");
        }

        public long Scalar(string sql, params object?[] parameters)
        {
            using var statement = new Statement(this, sql, parameters);
            if (!statement.Step()) throw new InvalidDataException("Не удалось получить данные из истории.");
            return statement.Int64(0);
        }

        public void Execute(string sql, params object?[] parameters)
        {
            using var statement = new Statement(this, sql, parameters);
            while (statement.Step()) { }
        }

        public void Dispose()
        {
            if (Handle != 0) sqlite3_close_v2(Handle);
        }
    }

    private sealed class Statement : IDisposable
    {
        private readonly Connection _db;
        private readonly nint _handle;

        public Statement(Connection db, string sql, params object?[] parameters)
        {
            _db = db;
            _db.Check(sqlite3_prepare_v2(db.Handle, sql, -1, out _handle, 0));
            try
            {
                for (int i = 0; i < parameters.Length; i++)
                {
                    int slot = i + 1;
                    _db.Check(parameters[i] switch
                    {
                        null => 0, // A fresh statement's unbound parameters are SQL NULL.
                        int n => sqlite3_bind_int64(_handle, slot, n),
                        long n => sqlite3_bind_int64(_handle, slot, n),
                        bool b => sqlite3_bind_int64(_handle, slot, b ? 1 : 0),
                        double d => sqlite3_bind_double(_handle, slot, d),
                        string s => sqlite3_bind_text16(_handle, slot, s, checked(s.Length * 2), -1),
                        _ => throw new ArgumentException("Unsupported history value.")
                    });
                }
            }
            catch
            {
                Dispose();
                throw;
            }
        }

        public bool Step()
        {
            int result = sqlite3_step(_handle);
            if (result == 100) return true; // SQLITE_ROW
            if (result != 101) _db.Check(result); // SQLITE_DONE
            return false;
        }

        public long Int64(int column) => sqlite3_column_int64(_handle, column);
        private bool IsNull(int column) => sqlite3_column_type(_handle, column) == 5;
        private int? Integer(int column) => IsNull(column) ? null : checked((int)Int64(column));
        private string? Text(int column)
        {
            nint ptr = sqlite3_column_text16(_handle, column);
            return ptr == 0 ? null : Marshal.PtrToStringUni(ptr, sqlite3_column_bytes16(_handle, column) / 2);
        }

        public IEnumerable<Reading> Readings()
        {
            while (Step())
            {
                var time = new DateTimeOffset(Int64(0), TimeSpan.Zero).ToOffset(TimeSpan.FromMinutes(Int64(1)));
                Enum.TryParse(Text(2), out PowerState state);
                yield return new Reading(time, state, Integer(3), Integer(4), Integer(5), Integer(6),
                    Integer(7), Integer(8), Integer(9), IsNull(10) ? null : sqlite3_column_double(_handle, 10),
                    IsNull(11) ? null : Int64(11) != 0, Text(12), Text(13), Text(14), Integer(15),
                    Int64(16) != 0, Int64(17) != 0, Int64(18) != 0);
            }
        }

        public void Dispose() => sqlite3_finalize(_handle);
    }

    private const string Library = "winsqlite3.dll";
    [DllImport(Library)] private static extern int sqlite3_open_v2(
        [MarshalAs(UnmanagedType.LPUTF8Str)] string path, out nint db, int flags, nint vfs);
    [DllImport(Library)] private static extern int sqlite3_close_v2(nint db);
    [DllImport(Library)] private static extern nint sqlite3_errmsg(nint db);
    [DllImport(Library)] private static extern int sqlite3_busy_timeout(nint db, int ms);
    [DllImport(Library)] private static extern int sqlite3_prepare_v2(
        nint db, [MarshalAs(UnmanagedType.LPUTF8Str)] string sql, int length, out nint statement, nint tail);
    [DllImport(Library)] private static extern int sqlite3_finalize(nint statement);
    [DllImport(Library)] private static extern int sqlite3_step(nint statement);
    [DllImport(Library)] private static extern int sqlite3_bind_int64(nint statement, int i, long value);
    [DllImport(Library)] private static extern int sqlite3_bind_double(nint statement, int i, double value);
    [DllImport(Library)] private static extern int sqlite3_bind_text16(
        nint statement, int i, [MarshalAs(UnmanagedType.LPWStr)] string value, int bytes, nint destructor);
    [DllImport(Library)] private static extern int sqlite3_column_type(nint statement, int i);
    [DllImport(Library)] private static extern long sqlite3_column_int64(nint statement, int i);
    [DllImport(Library)] private static extern double sqlite3_column_double(nint statement, int i);
    [DllImport(Library)] private static extern nint sqlite3_column_text16(nint statement, int i);
    [DllImport(Library)] private static extern int sqlite3_column_bytes16(nint statement, int i);
}
