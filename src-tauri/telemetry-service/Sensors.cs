using System.Management;
using System.Security.Principal;
using System.Text;
using LibreHardwareMonitor.Hardware;
using Microsoft.Win32;

internal static class Sensors
{
    private static readonly System.Management.EnumerationOptions WmiOptions = new() {
        ReturnImmediately = true, Rewindable = false, Timeout = TimeSpan.FromMilliseconds(300),
    };

    internal static int RunWorker()
    {
        using var identity = WindowsIdentity.GetCurrent();
        if (!identity.IsSystem || !Console.IsInputRedirected || !Console.IsOutputRedirected)
            return 2;
        var output = Console.Out;
        // Library diagnostics must not enter the structured response channel.
        Console.SetOut(TextWriter.Null);
        Computer computer = new() {
            IsCpuEnabled = true, IsGpuEnabled = true, IsMotherboardEnabled = true,
            IsControllerEnabled = true, IsStorageEnabled = true,
        };
        try
        {
            try { computer.Open(); }
            catch (Exception error) { Console.Error.WriteLine(error.GetType().Name); }
            while (Console.ReadLine() == "sample")
            {
                Dictionary<string, Reading> readings = [];
                foreach (var hardware in computer.Hardware.Take(64))
                    Visit(readings, hardware, hardware.HardwareType, 0);
                if (!readings.ContainsKey("cpuFanSpeed") || !readings.ContainsKey("systemFanSpeed"))
                    OemFans(readings);
                output.WriteLine(Encoding.UTF8.GetString(Wire.Encode(readings)));
                output.Flush();
            }
            return 0;
        }
        finally { computer.Close(); }
    }

    private static void Visit(Dictionary<string, Reading> readings, IHardware node, HardwareType root, int depth)
    {
        if (depth > 4) return;
        try
        {
            node.Update();
            var available = node.Sensors.Where(sensor => sensor.Value.HasValue).Take(192).ToArray();
            ISensor? cpuTemperature = null;
            if (node.HardwareType == HardwareType.Cpu)
                cpuTemperature = new[] { "CPU Package", "Core (Tctl/Tdie)", "Core(Tctl/Tdie)", "Core Max", "Core Average" }
                    .Select(name => available.FirstOrDefault(sensor => sensor.SensorType == SensorType.Temperature
                        && sensor.Name.Equals(name, StringComparison.OrdinalIgnoreCase)))
                    .FirstOrDefault(sensor => sensor != null);
            var gpu = root is HardwareType.GpuNvidia or HardwareType.GpuAmd or HardwareType.GpuIntel;
            foreach (var sensor in available)
            {
                if (sensor.Value is not float value || float.IsNaN(value) || float.IsInfinity(value)) continue;
                var name = sensor.Name.ToLowerInvariant();
                if (node.HardwareType == HardwareType.Cpu)
                {
                    if (sensor == cpuTemperature) Add(readings, "cpuTemperature", value, 1, 125);
                    if (sensor.SensorType == SensorType.Power && name is "cpu package" or "package")
                        Add(readings, "cpuPower", value, 1, 1000);
                    if (sensor.SensorType == SensorType.Clock && name.StartsWith("core", StringComparison.Ordinal)
                        && !name.Contains("effective")) Add(readings, "cpuFrequency", value, 1, 12000);
                    if (sensor.SensorType == SensorType.Load && name == "cpu total")
                        Add(readings, "cpuUtilization", value, 0, 100);
                }
                else if (gpu)
                {
                    switch (sensor.SensorType)
                    {
                        case SensorType.Temperature when name.Contains("hot spot") || name.Contains("hotspot"):
                            Add(readings, "gpuHotspotTemperature", value, 1, 130); break;
                        case SensorType.Temperature when name is "gpu core" or "gpu temperature":
                            Add(readings, "gpuTemperature", value, 1, 130); break;
                        case SensorType.Power when name is "gpu package" or "gpu power" or "gpu total board power" or "gpu board power" or "gpu ppt":
                            Add(readings, "gpuPower", value, 0, 2000); break;
                        case SensorType.Clock when name == "gpu core":
                            Add(readings, "gpuFrequency", value, 1, 12000); break;
                        case SensorType.Load when name is "gpu core" or "gpu total":
                            Add(readings, "gpuUtilization", value, 0, 100); break;
                        case SensorType.Fan:
                            Add(readings, "gpuFanRpm", value, 0, 30000); break;
                        case SensorType.Control when name.Contains("fan"):
                            Add(readings, "gpuFanSpeed", value, 0, 100); break;
                    }
                }
                else if (node.HardwareType == HardwareType.Storage && sensor.SensorType == SensorType.Temperature)
                    Add(readings, "diskTemperature", value, 1, 105);
                else if (sensor.SensorType == SensorType.Fan)
                {
                    if (name.Contains("cpu")) Add(readings, "cpuFanSpeed", value, 0, 30000);
                    if (name.Contains("system") || name.Contains("chassis") || name.Contains("case"))
                        Add(readings, "systemFanSpeed", value, 0, 30000);
                }
            }
            foreach (var child in node.SubHardware.Take(32))
                Visit(readings, child, root, depth + 1);
        }
        catch (Exception error) { Console.Error.WriteLine(error.GetType().Name); }
    }

    private static void Add(Dictionary<string, Reading> readings, string key, float value, int min, int max, string source = "lhm")
    {
        if (float.IsNaN(value) || value < min || value > max) return;
        var rounded = (int)Math.Round(value);
        if (!readings.TryGetValue(key, out var reading) || rounded > reading.Value)
            readings[key] = new(rounded, source);
    }

    internal static void MapFans(Dictionary<string, Reading> readings, uint? count, uint? first, uint? second)
    {
        if (count == 0 || count > 4) return;
        if (first is uint firstRpm && firstRpm <= 30000 && !readings.ContainsKey("cpuFanSpeed"))
            readings.Add("cpuFanSpeed", new((int)firstRpm, "lenovoWmi"));
        if (count != 1 && second is uint secondRpm && secondRpm <= 30000 && !readings.ContainsKey("systemFanSpeed"))
            readings.Add("systemFanSpeed", new((int)secondRpm, "lenovoWmi"));
    }

    private static void OemFans(Dictionary<string, Reading> readings)
    {
        try
        {
            using var bios = Registry.LocalMachine.OpenSubKey(@"HARDWARE\DESCRIPTION\System\BIOS");
            var manufacturer = (bios?.GetValue("SystemManufacturer") as string)?.Trim();
            bool lenovo = string.Equals(manufacturer, "LENOVO", StringComparison.OrdinalIgnoreCase);
            bool asus = string.Equals(manufacturer, "ASUSTeK COMPUTER INC.", StringComparison.OrdinalIgnoreCase);
            if (!lenovo && !asus) return;
            var scope = new ManagementScope(@"\\.\ROOT\WMI");
            var className = lenovo ? "LENOVO_GAMEZONE_DATA" : "AsusAtkWmi_WMNB";
            using var provider = new ManagementClass(scope, new ManagementPath(className), null);
            using var devices = provider.GetInstances(WmiOptions);
            using var cursor = devices.GetEnumerator();
            if (!cursor.MoveNext()) return;
            using var device = (ManagementObject)cursor.Current;
            if (cursor.MoveNext()) return;
            if (asus)
            {
                AsusFans(device, readings);
                return;
            }

            uint? Get(string name)
            {
                try
                {
                    using var method = device.GetMethodParameters(name);
                    if (method != null && method.Properties.Count != 0) return null;
                    using var output = device.InvokeMethod(name, method, new InvokeMethodOptions { Timeout = TimeSpan.FromMilliseconds(300) });
                    return output?.Properties["Data"] is { Type: CimType.UInt32, Value: uint value } ? value : null;
                }
                catch (Exception error) when (error is ManagementException or System.Runtime.InteropServices.COMException)
                { return null; }
            }
            var count = Get("GetFanCount");
            if (count == 0 || count > 4) return;
            MapFans(readings, count, Get("GetFan1Speed"), count == 1 ? null : Get("GetFan2Speed"));
        }
        catch (Exception error) when (error is ManagementException or UnauthorizedAccessException or System.Runtime.InteropServices.COMException)
        { }
    }

    private static void AsusFans(ManagementObject device, Dictionary<string, Reading> readings)
    {
        // Fixed fan status selectors for the DSTS read method.
        uint? Read(uint selector)
        {
            using var input = device.GetMethodParameters("DSTS");
            if (input?.Properties.Count != 1 || input.Properties["Device_ID"]?.Type != CimType.UInt32)
                return null;
            input["Device_ID"] = selector;
            using var response = device.InvokeMethod("DSTS", input, new InvokeMethodOptions { Timeout = TimeSpan.FromMilliseconds(300) });
            return response?.Properties["device_status"]?.Value as uint?;
        }
        if (!readings.ContainsKey("cpuFanSpeed") && AsusRpm(Read(0x00110013)) is int cpu)
            readings.Add("cpuFanSpeed", new(cpu, "asusWmi"));
        if (!readings.ContainsKey("systemFanSpeed") &&
            (AsusRpm(Read(0x00110014)) ?? AsusRpm(Read(0x00110031))) is int system)
            readings.Add("systemFanSpeed", new(system, "asusWmi"));
    }

    private static int? AsusRpm(uint? status)
    {
        // The low word is in hundreds of RPM. Require the provider's presence bit.
        if (status is not uint value || (value & 0x80010000) != 0x00010000 || (value & 0xffff) > 120)
            return null;
        return (int)(value & 0xffff) * 100;
    }

    internal static int SelfTest()
    {
        if (AsusRpm(0x00010017) != 2300 || AsusRpm(0x00010000) != 0 ||
            AsusRpm(0) != null || AsusRpm(0xffffffff) != null) return 2;
        Dictionary<string, Reading> readings = [];
        MapFans(readings, 2, 2300, 0);
        if (readings.Count != 2 || readings["cpuFanSpeed"].Value != 2300 || readings["systemFanSpeed"].Value != 0)
            return 2;
        readings.Clear();
        MapFans(readings, 1, 3900, 4000);
        if (readings.Count != 1 || readings["cpuFanSpeed"].Value != 3900)
            return 2;
        MapFans(readings, 2, 99999, 99999);
        return readings.Count == 1 ? 0 : 2;
    }
}
