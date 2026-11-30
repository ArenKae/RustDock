using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public sealed class TrayButton
{
    public IntPtr Toolbar;
    public int Index;
    public string Text = "";
    public IntPtr OwnerWindow;
    public uint OwnerProcess;
    public bool Hidden;
    public int Left, Top, Right, Bottom;

    public int CenterX { get { return (Left + Right) / 2; } }
    public int CenterY { get { return (Top + Bottom) / 2; } }
}

// Reads the buttons of the notification-area toolbars straight from Explorer (a toolbar message
// that takes a pointer needs the pointer to be valid in Explorer, so the buffer is allocated
// there). UI Automation only exposes these buttons when an accessibility client is active.
public static class TrayNative
{
    const uint TB_GETBUTTON = 0x0417;
    const uint TB_BUTTONCOUNT = 0x0418;
    const uint TB_GETITEMRECT = 0x041D;
    const uint TB_GETBUTTONTEXTW = 0x044B;
    const uint PROCESS_ACCESS = 0x0008 | 0x0010 | 0x0020 | 0x0400;
    const uint MEM_COMMIT_RESERVE = 0x3000;
    const uint MEM_RELEASE = 0x8000;
    const uint PAGE_READWRITE = 0x04;
    const byte TBSTATE_HIDDEN = 0x08;

    [StructLayout(LayoutKind.Sequential)]
    struct POINT { public int X; public int Y; }

    [StructLayout(LayoutKind.Sequential)]
    struct RECT { public int Left; public int Top; public int Right; public int Bottom; }

    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string className, string title);
    [DllImport("user32.dll")] static extern IntPtr SendMessageW(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint processId);
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr hwnd, ref POINT point);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint access, bool inherit, uint processId);
    [DllImport("kernel32.dll")] static extern IntPtr VirtualAllocEx(IntPtr process, IntPtr address, UIntPtr size, uint type, uint protect);
    [DllImport("kernel32.dll")] static extern bool VirtualFreeEx(IntPtr process, IntPtr address, UIntPtr size, uint type);
    [DllImport("kernel32.dll")] static extern bool ReadProcessMemory(IntPtr process, IntPtr address, byte[] buffer, int size, out IntPtr read);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);

    [DllImport("user32.dll")] static extern int GetMenuItemCount(IntPtr menu);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetMenuStringW(IntPtr menu, uint item, StringBuilder text, int capacity, uint flags);
    [DllImport("user32.dll")] static extern bool GetMenuItemRect(IntPtr hwnd, IntPtr menu, uint item, out RECT rect);

    const uint MN_GETHMENU = 0x01E1;
    const uint MF_BYPOSITION = 0x0400;

    public static string[] MenuLabels(IntPtr menuWindow)
    {
        IntPtr menu = SendMessageW(menuWindow, MN_GETHMENU, IntPtr.Zero, IntPtr.Zero);
        int count = menu == IntPtr.Zero ? 0 : GetMenuItemCount(menu);
        var labels = new string[Math.Max(count, 0)];
        for (int index = 0; index < labels.Length; index++)
        {
            var text = new StringBuilder(256);
            GetMenuStringW(menu, (uint)index, text, text.Capacity, MF_BYPOSITION);
            labels[index] = text.ToString();
        }
        return labels;
    }

    public static int[] MenuItemCenter(IntPtr menuWindow, int index)
    {
        IntPtr menu = SendMessageW(menuWindow, MN_GETHMENU, IntPtr.Zero, IntPtr.Zero);
        RECT rect;
        if (menu == IntPtr.Zero || !GetMenuItemRect(IntPtr.Zero, menu, (uint)index, out rect)) return null;
        return new[] { (rect.Left + rect.Right) / 2, (rect.Top + rect.Bottom) / 2 };
    }

    public static IntPtr Taskbar()
    {
        return FindWindowExW(IntPtr.Zero, IntPtr.Zero, "Shell_TrayWnd", null);
    }

    public static IntPtr OverflowWindow()
    {
        return FindWindowExW(IntPtr.Zero, IntPtr.Zero, "NotifyIconOverflowWindow", null);
    }

    public static bool OverflowVisible()
    {
        IntPtr overflow = OverflowWindow();
        return overflow != IntPtr.Zero && IsWindowVisible(overflow);
    }

    public static IntPtr OverflowToolbar()
    {
        return FindWindowExW(OverflowWindow(), IntPtr.Zero, "ToolbarWindow32", null);
    }

    public static int[] ChevronCenter()
    {
        IntPtr notify = FindWindowExW(Taskbar(), IntPtr.Zero, "TrayNotifyWnd", null);
        IntPtr chevron = FindWindowExW(notify, IntPtr.Zero, "Button", null);
        RECT rect;
        if (chevron == IntPtr.Zero || !GetWindowRect(chevron, out rect)) return null;
        return new[] { (rect.Left + rect.Right) / 2, (rect.Top + rect.Bottom) / 2 };
    }

    public static IntPtr[] Toolbars()
    {
        var found = new List<IntPtr>();
        IntPtr notify = FindWindowExW(Taskbar(), IntPtr.Zero, "TrayNotifyWnd", null);
        for (IntPtr bar = FindWindowExW(notify, IntPtr.Zero, "ToolbarWindow32", null); bar != IntPtr.Zero; bar = FindWindowExW(notify, bar, "ToolbarWindow32", null))
        {
            found.Add(bar);
        }
        IntPtr pager = FindWindowExW(notify, IntPtr.Zero, "SysPager", null);
        for (IntPtr bar = FindWindowExW(pager, IntPtr.Zero, "ToolbarWindow32", null); bar != IntPtr.Zero; bar = FindWindowExW(pager, bar, "ToolbarWindow32", null))
        {
            found.Add(bar);
        }
        IntPtr overflow = OverflowWindow();
        for (IntPtr bar = FindWindowExW(overflow, IntPtr.Zero, "ToolbarWindow32", null); bar != IntPtr.Zero; bar = FindWindowExW(overflow, bar, "ToolbarWindow32", null))
        {
            found.Add(bar);
        }
        return found.ToArray();
    }

    public static List<TrayButton> All()
    {
        var buttons = new List<TrayButton>();
        foreach (IntPtr toolbar in Toolbars())
        {
            buttons.AddRange(Read(toolbar));
        }
        return buttons;
    }

    public static List<TrayButton> Read(IntPtr toolbar)
    {
        var buttons = new List<TrayButton>();
        uint explorer;
        GetWindowThreadProcessId(toolbar, out explorer);
        IntPtr process = OpenProcess(PROCESS_ACCESS, false, explorer);
        if (process == IntPtr.Zero) return buttons;
        IntPtr remote = VirtualAllocEx(process, IntPtr.Zero, (UIntPtr)4096, MEM_COMMIT_RESERVE, PAGE_READWRITE);
        if (remote == IntPtr.Zero)
        {
            CloseHandle(process);
            return buttons;
        }
        try
        {
            int count = (int)SendMessageW(toolbar, TB_BUTTONCOUNT, IntPtr.Zero, IntPtr.Zero);
            POINT origin = new POINT();
            ClientToScreen(toolbar, ref origin);
            for (int index = 0; index < count; index++)
            {
                var button = new TrayButton { Toolbar = toolbar, Index = index };
                if (SendMessageW(toolbar, TB_GETBUTTON, (IntPtr)index, remote) == IntPtr.Zero) continue;
                byte[] raw = ReadRemote(process, remote, 32);
                if (raw == null) continue;
                int command = BitConverter.ToInt32(raw, 4);
                button.Hidden = (raw[8] & TBSTATE_HIDDEN) != 0;
                long data = BitConverter.ToInt64(raw, 16);
                if (data != 0)
                {
                    byte[] owner = ReadRemote(process, (IntPtr)data, 16);
                    if (owner != null)
                    {
                        button.OwnerWindow = (IntPtr)BitConverter.ToInt64(owner, 0);
                        uint ownerProcess;
                        GetWindowThreadProcessId(button.OwnerWindow, out ownerProcess);
                        button.OwnerProcess = ownerProcess;
                    }
                }
                if (SendMessageW(toolbar, TB_GETITEMRECT, (IntPtr)index, remote) != IntPtr.Zero)
                {
                    byte[] rect = ReadRemote(process, remote, 16);
                    if (rect != null)
                    {
                        button.Left = origin.X + BitConverter.ToInt32(rect, 0);
                        button.Top = origin.Y + BitConverter.ToInt32(rect, 4);
                        button.Right = origin.X + BitConverter.ToInt32(rect, 8);
                        button.Bottom = origin.Y + BitConverter.ToInt32(rect, 12);
                    }
                }
                int length = (int)SendMessageW(toolbar, TB_GETBUTTONTEXTW, (IntPtr)command, remote);
                if (length > 0 && length < 255)
                {
                    byte[] text = ReadRemote(process, remote, length * 2);
                    if (text != null) button.Text = Encoding.Unicode.GetString(text);
                }
                buttons.Add(button);
            }
        }
        finally
        {
            VirtualFreeEx(process, remote, UIntPtr.Zero, MEM_RELEASE);
            CloseHandle(process);
        }
        return buttons;
    }

    static byte[] ReadRemote(IntPtr process, IntPtr address, int size)
    {
        var buffer = new byte[size];
        IntPtr read;
        return ReadProcessMemory(process, address, buffer, size, out read) && (int)read == size ? buffer : null;
    }
}
