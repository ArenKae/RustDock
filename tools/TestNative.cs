using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public static class TestNative
{
    const uint MOUSEEVENTF_MOVE = 0x0001;
    const uint MOUSEEVENTF_LEFTDOWN = 0x0002;
    const uint MOUSEEVENTF_LEFTUP = 0x0004;
    const uint MOUSEEVENTF_RIGHTDOWN = 0x0008;
    const uint MOUSEEVENTF_RIGHTUP = 0x0010;
    const uint MOUSEEVENTF_WHEEL = 0x0800;
    const uint KEYEVENTF_KEYUP = 0x0002;
    const uint KEYEVENTF_UNICODE = 0x0004;
    const uint INPUT_KEYBOARD = 1;
    const uint GW_HWNDNEXT = 2;
    const uint GA_ROOT = 2;
    const uint SWP_NOSIZE = 0x0001;
    const uint SWP_NOMOVE = 0x0002;
    const uint SWP_NOZORDER = 0x0004;
    const uint SWP_NOACTIVATE = 0x0010;
    static readonly IntPtr HWND_TOPMOST = new IntPtr(-1);

    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left; public int Top; public int Right; public int Bottom; }

    [StructLayout(LayoutKind.Sequential)]
    public struct POINT { public int X; public int Y; }

    delegate bool EnumProc(IntPtr hwnd, IntPtr data);

    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc proc, IntPtr data);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint processId);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr hwnd, StringBuilder buffer, int capacity);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr hwnd, StringBuilder buffer, int capacity);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, int dx, int dy, uint data, UIntPtr extra);
    [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string className, string title);
    [DllImport("user32.dll")] static extern IntPtr GetTopWindow(IntPtr hwnd);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr hwnd, uint command);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(POINT point);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr hwnd, uint flags);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int width, int height, uint flags);

    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT point);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern int GetDlgCtrlID(IntPtr hwnd);
    [DllImport("user32.dll", EntryPoint = "GetWindowLongW")] public static extern int GetWindowLong(IntPtr hwnd, int index);
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hwnd, int command);
    [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern uint RegisterWindowMessageW(string name);
    [DllImport("user32.dll")] static extern IntPtr SendMessageTimeoutW(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam, uint flags, uint timeout, out IntPtr result);

    public static long SendWithTimeout(IntPtr hwnd, uint message, long wparam, long lparam, uint timeoutMilliseconds)
    {
        IntPtr result;
        const uint SMTO_ABORTIFHUNG = 0x0002;
        IntPtr sent = SendMessageTimeoutW(hwnd, message, new IntPtr(wparam), new IntPtr(lparam), SMTO_ABORTIFHUNG, timeoutMilliseconds, out result);
        return sent == IntPtr.Zero ? -1 : result.ToInt64();
    }

    public static bool MoveTo(IntPtr hwnd, int x, int y, int width, int height)
    {
        return SetWindowPos(hwnd, IntPtr.Zero, x, y, width, height, SWP_NOACTIVATE | SWP_NOZORDER);
    }

    public static IntPtr FindChild(IntPtr parent, string className)
    {
        return FindWindowExW(parent, IntPtr.Zero, className, null);
    }

    public static int ZIndex(IntPtr target)
    {
        int index = 0;
        for (IntPtr hwnd = GetTopWindow(IntPtr.Zero); hwnd != IntPtr.Zero; hwnd = GetWindow(hwnd, GW_HWNDNEXT))
        {
            if (hwnd == target) return index;
            index++;
        }
        return -1;
    }

    public static void TypeKey(byte key)
    {
        keybd_event(key, 0, 0, UIntPtr.Zero);
        keybd_event(key, 0, KEYEVENTF_KEYUP, UIntPtr.Zero);
    }

    [StructLayout(LayoutKind.Sequential)]
    struct KEYBDINPUT { public ushort Key; public ushort Scan; public uint Flags; public uint Time; public UIntPtr Extra; }

    [StructLayout(LayoutKind.Sequential)]
    struct MOUSEINPUT { public int X; public int Y; public uint Data; public uint Flags; public uint Time; public UIntPtr Extra; }

    [StructLayout(LayoutKind.Explicit)]
    struct INPUTUNION
    {
        [FieldOffset(0)] public MOUSEINPUT Mouse;
        [FieldOffset(0)] public KEYBDINPUT Keyboard;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct INPUT { public uint Type; public INPUTUNION Union; }

    [DllImport("user32.dll", SetLastError = true)] static extern uint SendInput(uint count, INPUT[] inputs, int size);

    public static void TypeText(string text, int delayMilliseconds)
    {
        foreach (char character in text)
        {
            var inputs = new INPUT[2];
            inputs[0].Type = INPUT_KEYBOARD;
            inputs[0].Union.Keyboard = new KEYBDINPUT { Scan = character, Flags = KEYEVENTF_UNICODE };
            inputs[1].Type = INPUT_KEYBOARD;
            inputs[1].Union.Keyboard = new KEYBDINPUT { Scan = character, Flags = KEYEVENTF_UNICODE | KEYEVENTF_KEYUP };
            SendInput(2, inputs, Marshal.SizeOf(typeof(INPUT)));
            System.Threading.Thread.Sleep(delayMilliseconds);
        }
    }

    public static uint ProcessOf(IntPtr hwnd)
    {
        uint processId;
        GetWindowThreadProcessId(hwnd, out processId);
        return processId;
    }

    public static string ClassOf(IntPtr hwnd)
    {
        var buffer = new StringBuilder(256);
        GetClassNameW(hwnd, buffer, buffer.Capacity);
        return buffer.ToString();
    }

    public static string TitleOf(IntPtr hwnd)
    {
        var buffer = new StringBuilder(512);
        GetWindowTextW(hwnd, buffer, buffer.Capacity);
        return buffer.ToString();
    }

    public static IntPtr FindProcessWindow(uint processId, string className, string title)
    {
        IntPtr found = IntPtr.Zero;
        EnumWindows((hwnd, data) =>
        {
            if (ProcessOf(hwnd) != processId) return true;
            if (!string.IsNullOrEmpty(className) && ClassOf(hwnd) != className) return true;
            if (!string.IsNullOrEmpty(title) && TitleOf(hwnd) != title) return true;
            found = hwnd;
            return false;
        }, IntPtr.Zero);
        return found;
    }

    public static IntPtr[] VisibleWindows()
    {
        var windows = new List<IntPtr>();
        EnumWindows((hwnd, data) =>
        {
            if (IsWindowVisible(hwnd)) windows.Add(hwnd);
            return true;
        }, IntPtr.Zero);
        return windows.ToArray();
    }

    public static IntPtr RootWindowAt(int x, int y)
    {
        var point = new POINT { X = x, Y = y };
        return GetAncestor(WindowFromPoint(point), GA_ROOT);
    }

    public static bool RaiseWithoutActivating(IntPtr hwnd)
    {
        return SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE);
    }

    public static void Click(int x, int y)
    {
        SetCursorPos(x, y);
        mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, UIntPtr.Zero);
        mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, UIntPtr.Zero);
    }

    public static void RightClick(int x, int y)
    {
        SetCursorPos(x, y);
        mouse_event(MOUSEEVENTF_RIGHTDOWN, 0, 0, 0, UIntPtr.Zero);
        mouse_event(MOUSEEVENTF_RIGHTUP, 0, 0, 0, UIntPtr.Zero);
    }

    public static void MovePointer(int x, int y)
    {
        SetCursorPos(x, y);
        mouse_event(MOUSEEVENTF_MOVE, 0, 0, 0, UIntPtr.Zero);
    }

    public static void Wheel(int x, int y, int notches)
    {
        SetCursorPos(x, y);
        mouse_event(MOUSEEVENTF_WHEEL, 0, 0, unchecked((uint)(notches * 120)), UIntPtr.Zero);
    }

    public static void KeyChord(byte modifier, byte key)
    {
        keybd_event(modifier, 0, 0, UIntPtr.Zero);
        keybd_event(key, 0, 0, UIntPtr.Zero);
        keybd_event(key, 0, KEYEVENTF_KEYUP, UIntPtr.Zero);
        keybd_event(modifier, 0, KEYEVENTF_KEYUP, UIntPtr.Zero);
    }
}

public sealed class DisplayTopology
{
    const uint QDC_ONLY_ACTIVE_PATHS = 0x2;
    const uint SDC_USE_SUPPLIED_DISPLAY_CONFIG = 0x20;
    const uint SDC_APPLY = 0x80;
    const uint SDC_ALLOW_CHANGES = 0x400;
    const uint GET_SOURCE_NAME = 1;
    const int PATH_SIZE = 72;
    const int MODE_SIZE = 64;
    const int SOURCE_NAME_SIZE = 84;

    [DllImport("user32.dll")] static extern int GetDisplayConfigBufferSizes(uint flags, out uint pathCount, out uint modeCount);
    [DllImport("user32.dll")] static extern int QueryDisplayConfig(uint flags, ref uint pathCount, [Out] byte[] paths, ref uint modeCount, [Out] byte[] modes, IntPtr topology);
    [DllImport("user32.dll")] static extern int SetDisplayConfig(uint pathCount, byte[] paths, uint modeCount, byte[] modes, uint flags);
    [DllImport("user32.dll")] static extern int DisplayConfigGetDeviceInfo(byte[] packet);

    readonly uint pathCount;
    readonly uint modeCount;
    readonly byte[] paths;
    readonly byte[] modes;

    DisplayTopology(uint pathCount, byte[] paths, uint modeCount, byte[] modes)
    {
        this.pathCount = pathCount;
        this.paths = paths;
        this.modeCount = modeCount;
        this.modes = modes;
    }

    public static DisplayTopology Capture()
    {
        uint pathCount, modeCount;
        Check(GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, out pathCount, out modeCount), "GetDisplayConfigBufferSizes");
        var paths = new byte[pathCount * PATH_SIZE];
        var modes = new byte[modeCount * MODE_SIZE];
        Check(QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, ref pathCount, paths, ref modeCount, modes, IntPtr.Zero), "QueryDisplayConfig");
        return new DisplayTopology(pathCount, paths, modeCount, modes);
    }

    public string[] SourceNames()
    {
        var names = new string[pathCount];
        for (int index = 0; index < pathCount; index++)
        {
            names[index] = SourceName(index);
        }
        return names;
    }

    public void ApplyWithout(string sourceName)
    {
        int removed = Array.IndexOf(SourceNames(), sourceName);
        if (removed < 0) throw new InvalidOperationException("no active path for " + sourceName);
        var kept = new byte[(pathCount - 1) * PATH_SIZE];
        Buffer.BlockCopy(paths, 0, kept, 0, removed * PATH_SIZE);
        Buffer.BlockCopy(paths, (removed + 1) * PATH_SIZE, kept, removed * PATH_SIZE, (int)(pathCount - removed - 1) * PATH_SIZE);
        Check(SetDisplayConfig(pathCount - 1, kept, modeCount, modes, SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES), "SetDisplayConfig(detach)");
    }

    public void Restore()
    {
        Check(SetDisplayConfig(pathCount, paths, modeCount, modes, SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES), "SetDisplayConfig(restore)");
    }

    string SourceName(int index)
    {
        int offset = index * PATH_SIZE;
        var packet = new byte[SOURCE_NAME_SIZE];
        BitConverter.GetBytes(GET_SOURCE_NAME).CopyTo(packet, 0);
        BitConverter.GetBytes((uint)SOURCE_NAME_SIZE).CopyTo(packet, 4);
        Buffer.BlockCopy(paths, offset, packet, 8, 12);
        Check(DisplayConfigGetDeviceInfo(packet), "DisplayConfigGetDeviceInfo");
        return Encoding.Unicode.GetString(packet, 20, 64).TrimEnd('\0');
    }

    static void Check(int status, string call)
    {
        if (status != 0) throw new InvalidOperationException(call + " failed with " + status);
    }
}
