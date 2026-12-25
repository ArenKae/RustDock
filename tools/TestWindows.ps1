# Helpers for GUI test scripts, dot-sourced after tools\TestNative.cs is loaded. They keep every
# window the tests create on the monitor the test is about: nothing is shown before it has been
# moved there, and no helper opens a console window.

Add-Type -Namespace TestWin -Name Dpi -MemberDefinition @'
[DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
'@

$SW_SHOWNORMAL = 1
$SW_MAXIMIZE = 3
$SW_SHOWNA = 8

function Wait-ForWindow([scriptblock] $Find, [double] $TimeoutSeconds = 8) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while ($watch.Elapsed.TotalSeconds -lt $TimeoutSeconds) {
        $found = & $Find
        if ($found -and $found -ne [IntPtr]::Zero) { return $found }
        Start-Sleep -Milliseconds 50
    }
    [IntPtr]::Zero
}

# Notepad remembers its last position, which on this machine is the primary monitor. Started
# hidden, it never shows there: its window is moved first and only then made visible.
function Start-HiddenNotepad {
    param([int] $Left, [int] $Top, [int] $Width = 900, [int] $Height = 600, [switch] $Maximize)
    $process = Start-Process notepad.exe -WindowStyle Hidden -PassThru
    $window = Wait-ForWindow { [TestNative]::FindProcessWindow([uint32]$process.Id, 'Notepad', '') }
    if ($window -eq [IntPtr]::Zero) { throw 'Notepad did not create its window' }
    [void][TestNative]::MoveTo($window, $Left, $Top, $Width, $Height)
    [void][TestNative]::ShowWindow($window, $(if ($Maximize) { $SW_MAXIMIZE } else { $SW_SHOWNORMAL }))
    [pscustomobject]@{ Process = $process; Window = $window }
}

# A borderless black window covering a monitor, like a fullscreen video or game. It runs on its own
# thread inside the calling process and is closed by Stop-FullscreenProbe. With -Player it has two
# more windows, both still hidden: an owned bar along its bottom edge, like a player's fullscreen
# controller, and a dialog without an owner. With -Windowed it starts as an ordinary window;
# Set-ProbeMode switches it without changing the foreground window.
function Start-FullscreenProbe {
    param(
        [Parameter(Mandatory)] [int] $Left, [Parameter(Mandatory)] [int] $Top,
        [Parameter(Mandatory)] [int] $Width, [Parameter(Mandatory)] [int] $Height,
        [string] $Title = 'RustDock Fullscreen Probe', [switch] $Player, [switch] $Windowed
    )
    $mode = if ($Windowed) { 'window' } else { 'fullscreen' }
    $state = [hashtable]::Synchronized(@{ Close = $false; Handle = [IntPtr]::Zero; Controller = [IntPtr]::Zero; Dialog = [IntPtr]::Zero; Wanted = $mode; Mode = ''; Error = $null })
    $runspace = [runspacefactory]::CreateRunspace()
    $runspace.ApartmentState = [Threading.ApartmentState]::STA
    $runspace.ThreadOptions = 'ReuseThread'
    $runspace.Open()
    $shell = [powershell]::Create()
    $shell.Runspace = $runspace
    [void]$shell.AddScript({
            param($state, $left, $top, $width, $height, $title, $player)
            try {
                [void][TestWin.Dpi]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))
                Add-Type -AssemblyName System.Windows.Forms, System.Drawing
                [System.Windows.Forms.Application]::EnableVisualStyles()
                $form = [System.Windows.Forms.Form]::new()
                $form.Text = $title
                $form.StartPosition = 'Manual'
                $applyMode = {
                    $wanted = $state.Wanted
                    if ($wanted -eq $state.Mode) { return }
                    if ($wanted -eq 'fullscreen') {
                        $form.WindowState = 'Normal'
                        $form.FormBorderStyle = 'None'
                        $form.Bounds = [System.Drawing.Rectangle]::new($left, $top, $width, $height)
                    }
                    else {
                        $form.FormBorderStyle = 'Sizable'
                        $form.Bounds = [System.Drawing.Rectangle]::new($left + [int]($width / 4), $top + [int]($height / 4), [int]($width / 2), [int]($height / 2))
                        if ($wanted -eq 'maximized') { $form.WindowState = 'Maximized' }
                    }
                    $state.Mode = $wanted
                }
                & $applyMode
                $form.BackColor = [System.Drawing.Color]::Black
                $form.KeyPreview = $true
                $form.Add_KeyDown({ if ($_.KeyCode -eq 'Escape') { $form.Close() } })
                $form.Add_Shown({
                        if ($player) {
                            $bar = [System.Windows.Forms.Form]::new()
                            $bar.FormBorderStyle = 'None'
                            $bar.ShowInTaskbar = $false
                            $bar.StartPosition = 'Manual'
                            $bar.Bounds = [System.Drawing.Rectangle]::new($left + [int](($width - 800) / 2), $top + $height - 64, 800, 64)
                            $bar.BackColor = [System.Drawing.Color]::DimGray
                            $bar.Owner = $form
                            $state.Controller = $bar.Handle
                            $dialog = [System.Windows.Forms.Form]::new()
                            $dialog.Text = "$title Dialog"
                            $dialog.StartPosition = 'Manual'
                            $dialog.Bounds = [System.Drawing.Rectangle]::new($left + 200, $top + 200, 400, 250)
                            $state.Dialog = $dialog.Handle
                        }
                        $state.Handle = $form.Handle
                    })
                $timer = [System.Windows.Forms.Timer]::new()
                $timer.Interval = 100
                $timer.Add_Tick({ if ($state.Close) { $form.Close() } else { & $applyMode } })
                $timer.Start()
                [System.Windows.Forms.Application]::Run($form)
                if ($dialog) { $dialog.Dispose() }
            }
            catch { $state.Error = "$_" }
        })
    foreach ($argument in @($state, $Left, $Top, $Width, $Height, $Title, [bool]$Player)) {
        [void]$shell.AddArgument($argument)
    }
    $async = $shell.BeginInvoke()
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while ($state.Handle -eq [IntPtr]::Zero -and -not $state.Error -and $watch.Elapsed.TotalSeconds -lt 10) {
        Start-Sleep -Milliseconds 50
    }
    if ($state.Error -or $state.Handle -eq [IntPtr]::Zero) { throw "the fullscreen probe did not start: $($state.Error)" }
    [pscustomobject]@{ State = $state; Shell = $shell; Runspace = $runspace; Async = $async; Window = [IntPtr]$state.Handle; Controller = [IntPtr]$state.Controller; Dialog = [IntPtr]$state.Dialog }
}

function Set-ProbeMode($Probe, [ValidateSet('fullscreen', 'window', 'maximized')] [string] $Mode) {
    $Probe.State.Wanted = $Mode
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while ($Probe.State.Mode -ne $Mode -and $watch.Elapsed.TotalSeconds -lt 3) { Start-Sleep -Milliseconds 20 }
    if ($Probe.State.Mode -ne $Mode) { throw "the probe did not switch to '$Mode'" }
}

function Stop-FullscreenProbe($Probe) {
    if ($null -eq $Probe) { return }
    $Probe.State.Close = $true
    [void]$Probe.Async.AsyncWaitHandle.WaitOne(5000)
    $Probe.Shell.Dispose()
    $Probe.Runspace.Dispose()
}
