RustDock {version}
A small dock for Windows 10 and 11 (64-bit).

Getting started
  1. Run rustdock.exe. The dock appears on your primary monitor.
  2. Right-click an icon for its menu, or the space around the icons for "Dock settings".
  3. In the settings, "Start with Windows" (Dock page, Behavior card) starts RustDock
     when you sign in.
  4. "Quit RustDock" is at the bottom of every right-click menu: the one on an icon and the one
     on the space around the icons.

Where things are kept
  Settings:  %LOCALAPPDATA%\RustDock\config.json
  Logs:      %LOCALAPPDATA%\RustDock\logs\
  Startup:   one value named RustDock under
             HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run

Command line
  rustdock.exe --config <path>      use another config file (it gets its own startup entry)
  rustdock.exe --monitor <index>    show the dock on that monitor, this time only
  rustdock.exe --list-monitors      print the monitors and their indexes

In this folder
  rustdock.exe        the program
  *.dll               the Microsoft Visual C++ runtime the program needs, kept next to it
                      so it starts on a PC without the Visual C++ Redistributable installed

Uninstall
  Switch off "Start with Windows", choose "Quit RustDock", then delete this folder and
  %LOCALAPPDATA%\RustDock.
