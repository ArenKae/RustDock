using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Threading;

public sealed class StateWatch
{
    const int GWL_EXSTYLE = -20;
    const int WS_EX_TOPMOST = 0x8;

    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll", EntryPoint = "GetWindowLongW")] static extern int GetWindowLong(IntPtr hwnd, int index);

    readonly IntPtr hwnd;
    readonly List<string> states = new List<string>();
    readonly Thread thread;
    volatile bool stopped;

    public StateWatch(IntPtr hwnd)
    {
        this.hwnd = hwnd;
        thread = new Thread(Run) { IsBackground = true, Priority = ThreadPriority.AboveNormal };
        thread.Start();
    }

    void Run()
    {
        string last = null;
        while (!stopped)
        {
            string state = (IsWindowVisible(hwnd) ? "V" : "H") + ((GetWindowLong(hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST) != 0 ? "T" : "n");
            if (state != last)
            {
                lock (states) { states.Add(state); }
                last = state;
            }
            Thread.Yield();
        }
    }

    public string[] Stop()
    {
        stopped = true;
        thread.Join();
        lock (states) { return states.ToArray(); }
    }
}
