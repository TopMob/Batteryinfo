using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32.SafeHandles;

namespace Volt.Core;

/// Read-only, synchronous Windows battery queries. Only dynamic measurements
/// are requested during routine polls.
internal static class BatteryReader
{
    private static readonly object Gate = new();
    private static List<Device> devices = [];
    private static long discoverAt, retryAt;
    private static byte lastAC = 255;
    private static int invalidate;

    // Called by the UI on resume or device change. Do not block it on driver I/O.
    public static void Invalidate() => Interlocked.Exchange(ref invalidate, 1);

    public static Reading Read()
    {
        lock (Gate) return ReadLocked();
    }

    private static Reading ReadLocked()
    {
        var now = DateTimeOffset.Now;
        if (!GetSystemPowerStatus(out var power))
            power = new SystemPower { AC = 255, Flags = 255, Percent = 255 };

        var packs = ReadPacks(power);
        bool known = power.Flags != 255;
        bool? online = power.AC switch { 0 => false, 1 => true, _ => null };
        if (packs.Count == 0 && known && (power.Flags & 128) != 0)
            return new(now, PowerState.NoBattery, Online: online);

        // Windows reports the system-wide percentage (including any reserve).
        // Add mWh/mW only when every pack supplied a value in absolute units.
        var single = packs.Count == 1 ? packs[0] : null;
        int? Sum(Func<Pack, int?> select)
        {
            long total = 0;
            foreach (var pack in packs)
            {
                if (select(pack) is not int value) return null;
                total += value;
            }
            return packs.Count > 0 && total is > int.MinValue and <= int.MaxValue ? (int)total : null;
        }

        var remaining = Sum(p => p.Remaining);
        var full = Sum(p => p.Full);
        var rate = Sum(p => p.Rate);
        int? percent = power.Percent <= 100 ? power.Percent : null;
        percent ??= single?.Percent ?? Percentage(remaining, full);

        bool Has(Status flag) => packs.Any(p => (p.Flags & flag) != 0);
        if (packs.Count > 0) online ??= Has(Status.Online);
        bool charging = packs.Count > 0 ? Has(Status.Charging) : known && (power.Flags & 8) != 0;
        bool discharging = Has(Status.Discharging);
        bool critical = Has(Status.Critical) || (known && (power.Flags & 4) != 0);
        var state = (charging, discharging) switch
        {
            (true, false) => PowerState.Charging,
            (false, true) => PowerState.Discharging,
            _ when rate > 0 => PowerState.Charging,
            _ when rate < 0 => PowerState.Discharging,
            _ when online == true && percent == 100 => PowerState.Full,
            _ when online == true => PowerState.PluggedIn,
            _ when online == false => PowerState.OnBattery,
            _ => PowerState.Unknown
        };
        int? seconds = state is PowerState.Discharging or PowerState.OnBattery
            ? Positive(power.LifeSeconds) ?? single?.Seconds : null;

        return new(now, state, percent, remaining, full, Sum(p => p.Design), rate,
            single?.Voltage, single?.Cycles, single?.Temperature, online,
            packs.Count > 1 ? $"{packs.Count} batteries" : single?.Device,
            single?.Manufacturer, single?.Chemistry, seconds, critical);
    }

    private static int? Percentage(int? remaining, int? full) =>
        remaining >= 0 && full > 0 ? (int)Math.Min(100, 100L * remaining.Value / full.Value) : null;

    private static int? Positive(uint value) => value is > 0 and <= int.MaxValue ? (int)value : null;

    private sealed record Pack(Status Flags, int? Percent, int? Remaining, int? Full,
        int? Design, int? Rate, int? Voltage, int? Cycles, double? Temperature,
        string? Device, string? Manufacturer, string? Chemistry, int? Seconds);

    private static readonly Guid BatteryClass = new("72631E54-78A4-11D0-BCF7-00AA00B7B32A");

    private sealed class Device(string path)
    {
        public readonly string Path = path;
        public uint Tag;
        public Info Info;
        public Status Flags;
        public uint PreviousCapacity;
        public string? Name, Manufacturer, Chemistry;
        public bool ReportsTemperature;
    }

    private static List<Pack> ReadPacks(SystemPower power)
    {
        var ticks = Environment.TickCount64;
        if (Interlocked.Exchange(ref invalidate, 0) != 0)
        {
            devices.Clear();
            discoverAt = retryAt = 0;
        }

        bool powerChanged = lastAC != power.AC;
        lastAC = power.AC;
        bool absent = power.Flags != 255 && (power.Flags & 128) != 0;
        bool needTime = Positive(power.LifeSeconds) is null;
        var packs = new List<Pack>();
        // Some drivers expose only system power status. Avoid scanning every
        // 10 seconds when the native battery interface remains unavailable.
        if (devices.Count == 0 && !powerChanged && ticks < retryAt) return packs;
        if (ticks < discoverAt && absent == (devices.Count == 0))
        {
            foreach (var device in devices)
            {
                if (ReadPack(device, discover: false, powerChanged, needTime) is not Pack pack) break;
                packs.Add(pack);
            }
            if (packs.Count == devices.Count) return packs;
            // Stale tag, disconnected device or I/O error. Rediscover immediately.
            packs.Clear();
        }

        var available = new List<Device>();
        foreach (var path in DiscoverPaths())
        {
            var device = devices.Find(d => string.Equals(d.Path, path, StringComparison.OrdinalIgnoreCase))
                ?? new Device(path);
            if (ReadPack(device, discover: true, powerChanged, needTime) is not Pack pack) continue;
            available.Add(device);
            packs.Add(pack);
        }
        devices = available;
        retryAt = devices.Count == 0 && !absent ? ticks + 60_000 : 0;
        discoverAt = ticks + 60 * 60 * 1000;
        return packs;
    }

    private static unsafe List<string> DiscoverPaths()
    {
        var paths = new List<string>();
        const uint PresentInterfaces = 0x02 | 0x10;
        var set = SetupDiGetClassDevsW(in BatteryClass, 0, 0, PresentInterfaces);
        if (set == -1) return paths;
        try
        {
            var data = new DeviceInterface { Size = sizeof(DeviceInterface) };
            for (uint i = 0; SetupDiEnumDeviceInterfaces(set, 0, in BatteryClass, i, ref data); ++i)
            {
                SetupDiGetDeviceInterfaceDetailW(set, ref data, null, 0, out int size, 0);
                if (size is < 6 or > 65536) continue;
                byte[] detail = new byte[size];
                fixed (byte* ptr = detail)
                {
                    // The Unicode detail structure is padded on x64, but its
                    // variable-length path starts at byte 4 on both architectures.
                    *(int*)ptr = IntPtr.Size == 8 ? 8 : 6;
                    if (!SetupDiGetDeviceInterfaceDetailW(set, ref data, ptr, size, out _, 0)) continue;
                }
                paths.Add(Encoding.Unicode.GetString(detail, 4, size - 4).TrimEnd('\0'));
            }
        }
        finally { SetupDiDestroyDeviceInfoList(set); }
        return paths;
    }

    private static Pack? ReadPack(Device device, bool discover, bool powerChanged, bool needTime)
    {
        // Cache paths, not open handles, so removable batteries remain free
        // between polls. The status query itself rejects an obsolete tag.
        const uint GenericRead = 0x80000000, ShareReadWrite = 3, OpenExisting = 3;
        using var handle = CreateFileW(device.Path, GenericRead, ShareReadWrite, 0, OpenExisting, 0, 0);
        if (handle.IsInvalid) return null;
        uint tag = device.Tag;
        if (discover && (!Query(handle, QueryTag, 0u, out tag) || tag == 0)) return null;
        if (!Query(handle, QueryStatus, new WaitStatus { Tag = tag }, out BatteryStatus status))
            return null;

        const uint SystemBattery = 0x80000000, Relative = 0x40000000, ShortTerm = 0x20000000;
        // Full capacity and cycle count share one driver request with design
        // capacity. Refresh hourly, at power-state transitions and when a
        // recalibrating pack first reports more energy than its old maximum.
        bool exceededFull = status.Capacity <= int.MaxValue && status.Capacity > device.Info.Full
            && device.PreviousCapacity <= device.Info.Full;
        bool refresh = discover || powerChanged || status.Flags != device.Flags || exceededFull;
        if (refresh)
        {
            if (!Query(handle, QueryInformation, new InfoRequest(tag, Level.Information), out Info updated) ||
                (updated.Capabilities & (SystemBattery | ShortTerm)) != SystemBattery) return null;
            device.Info = updated;
            device.Flags = status.Flags;
            if (device.Tag != tag)
            {
                device.Tag = tag;
                device.Name = ReadText(handle, tag, Level.DeviceName);
                device.Manufacturer = ReadText(handle, tag, Level.Manufacturer);
                var chemistry = Encoding.ASCII.GetString(BitConverter.GetBytes(updated.Chemistry)).TrimEnd('\0', ' ');
                device.Chemistry = chemistry.Length > 0 ? chemistry : null;
            }
        }

        device.PreviousCapacity = status.Capacity;
        var info = device.Info;
        bool absolute = (info.Capabilities & Relative) == 0;
        int? remaining = status.Capacity <= int.MaxValue ? (int)status.Capacity : null;
        var full = Positive(info.Full);
        double? temperature = (refresh || device.ReportsTemperature) &&
            Query(handle, QueryInformation, new InfoRequest(tag, Level.Temperature), out uint kelvin10)
            && kelvin10 is > 0 and < 5000 ? kelvin10 / 10.0 - 273.15 : null;
        device.ReportsTemperature = temperature.HasValue;
        int? seconds = needTime && (status.Flags & Status.Discharging) != 0 && Query(handle,
            QueryInformation, new InfoRequest(tag, Level.EstimatedTime), out uint time) ? Positive(time) : null;
        return new Pack(status.Flags, Percentage(remaining, full), absolute ? remaining : null,
            absolute ? full : null, absolute ? Positive(info.Design) : null,
            absolute && status.Rate != int.MinValue ? status.Rate : null,
            Positive(status.Voltage), Positive(info.Cycles), temperature,
            device.Name, device.Manufacturer, device.Chemistry, seconds);
    }

    private static unsafe string? ReadText(SafeFileHandle handle, uint tag, Level level)
    {
        var request = new InfoRequest(tag, level);
        const int Capacity = 128; // MAX_BATTERY_STRING_SIZE in bytes
        byte* text = stackalloc byte[Capacity];
        if (!DeviceIoControl(handle, QueryInformation, &request, sizeof(InfoRequest),
            text, Capacity, out int count, 0) || count is <= 0 or > Capacity) return null;
        var value = Encoding.Unicode.GetString(text, count).TrimEnd('\0').Trim();
        return value.Length > 0 ? value : null;
    }

    private static unsafe bool Query<TIn, TOut>(SafeFileHandle handle, uint code, TIn input, out TOut output)
        where TIn : unmanaged where TOut : unmanaged
    {
        output = default;
        fixed (TOut* buffer = &output)
            return DeviceIoControl(handle, code, &input, sizeof(TIn), buffer, sizeof(TOut),
                out int count, 0) && count == sizeof(TOut);
    }

    // Windows SDK poclass.h. All requests use FILE_READ_ACCESS, with zero waits.
    private const uint QueryTag = 0x294040, QueryInformation = 0x294044, QueryStatus = 0x29404C;
    private enum Level : uint { Information = 0, Temperature = 2, EstimatedTime = 3, DeviceName = 4, Manufacturer = 6 }
    [Flags] private enum Status : uint { Online = 1, Discharging = 2, Charging = 4, Critical = 8 }
    [StructLayout(LayoutKind.Sequential)] private struct InfoRequest(uint tag, Level level)
    {
        public uint Tag = tag;
        public Level Level = level;
        public uint AtRate;
    }
    [StructLayout(LayoutKind.Sequential)] private struct Info
    {
        public uint Capabilities, TechnologyAndPadding, Chemistry, Design, Full, Alert1, Alert2, CriticalBias, Cycles;
    }
    [StructLayout(LayoutKind.Sequential)] private struct WaitStatus
    {
        public uint Tag, Timeout, PowerState, LowCapacity, HighCapacity;
    }
    [StructLayout(LayoutKind.Sequential)] private struct BatteryStatus
    {
        public Status Flags;
        public uint Capacity, Voltage;
        public int Rate;
    }
    [StructLayout(LayoutKind.Sequential)] private struct SystemPower
    {
        public byte AC, Flags, Percent, Saver;
        public uint LifeSeconds, FullLifeSeconds;
    }
    [StructLayout(LayoutKind.Sequential)] private struct DeviceInterface
    {
        public int Size;
        public Guid Class;
        public uint Flags;
        public nuint Reserved;
    }

    [DllImport("kernel32.dll")]
    private static extern bool GetSystemPowerStatus(out SystemPower power);
    [DllImport("setupapi.dll", ExactSpelling = true)]
    private static extern nint SetupDiGetClassDevsW(in Guid guid, nint enumerator, nint owner, uint flags);
    [DllImport("setupapi.dll")]
    private static extern bool SetupDiEnumDeviceInterfaces(nint set, nint device, in Guid guid, uint index,
        ref DeviceInterface data);
    [DllImport("setupapi.dll", ExactSpelling = true)]
    private static extern unsafe bool SetupDiGetDeviceInterfaceDetailW(nint set, ref DeviceInterface data,
        void* detail, int size, out int required, nint device);
    [DllImport("setupapi.dll")]
    private static extern bool SetupDiDestroyDeviceInfoList(nint set);
    [DllImport("kernel32.dll", ExactSpelling = true, CharSet = CharSet.Unicode)]
    private static extern SafeFileHandle CreateFileW(string path, uint access, uint share, nint security,
        uint disposition, uint attributes, nint template);
    [DllImport("kernel32.dll")]
    private static extern unsafe bool DeviceIoControl(SafeFileHandle handle, uint code, void* input,
        int inputLength, void* output, int outputLength, out int returned, nint overlapped);
}
