// Single-instance probe: a later instance hands activation to the first one and exits.
using System;
using System.Drawing;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;

static class HandoffProbe
{
    [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern uint RegisterWindowMessageW(string name);
    [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr context);

    static readonly IntPtr HWND_BROADCAST = new IntPtr(0xffff);

    [STAThread]
    static int Main(string[] args)
    {
        if (args.Length == 0 || args[0] == "--exit") return 0;
        string name = args[0];
        string log = args[1];
        uint message = RegisterWindowMessageW("RustDock.HandoffProbe." + name);
        bool first;
        using (var mutex = new Mutex(true, "Local\\RustDock.HandoffProbe." + name, out first))
        {
            if (!first)
            {
                File.AppendAllText(log, "hand-off sent\r\n");
                PostMessageW(HWND_BROADCAST, message, IntPtr.Zero, IntPtr.Zero);
                return 0;
            }
            SetProcessDpiAwarenessContext(new IntPtr(-4));
            var bounds = new Rectangle(int.Parse(args[2]), int.Parse(args[3]), int.Parse(args[4]), int.Parse(args[5]));
            Application.Run(new ProbeForm(message, log, bounds));
        }
        return 0;
    }
}

sealed class ProbeForm : Form
{
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();

    readonly uint message;
    readonly string log;

    public ProbeForm(uint message, string log, Rectangle bounds)
    {
        this.message = message;
        this.log = log;
        Text = "RustDock Handoff Probe";
        StartPosition = FormStartPosition.Manual;
        Bounds = bounds;
        BackColor = Color.DarkSlateBlue;
    }

    protected override void WndProc(ref Message m)
    {
        if (message != 0 && (uint)m.Msg == message)
        {
            if (WindowState == FormWindowState.Minimized) WindowState = FormWindowState.Normal;
            bool accepted = SetForegroundWindow(Handle);
            File.AppendAllText(log, "activate returned=" + accepted + " foreground_is_self=" + (GetForegroundWindow() == Handle) + "\r\n");
        }
        base.WndProc(ref m);
    }
}
