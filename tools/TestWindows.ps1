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
# thread inside the calling process and is closed by Stop-FullscreenProbe.
function Start-FullscreenProbe {
    param(
        [Parameter(Mandatory)] [int] $Left, [Parameter(Mandatory)] [int] $Top,
        [Parameter(Mandatory)] [int] $Width, [Parameter(Mandatory)] [int] $Height,
        [string] $Title = 'RustDock Fullscreen Probe', [switch] $Captioned
    )
    $state = [hashtable]::Synchronized(@{ Close = $false; Handle = [IntPtr]::Zero; Error = $null })
    $runspace = [runspacefactory]::CreateRunspace()
    $runspace.ApartmentState = [Threading.ApartmentState]::STA
    $runspace.ThreadOptions = 'ReuseThread'
    $runspace.Open()
    $shell = [powershell]::Create()
    $shell.Runspace = $runspace
    [void]$shell.AddScript({
            param($state, $left, $top, $width, $height, $title, $captioned)
            try {
                [void][TestWin.Dpi]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))
                Add-Type -AssemblyName System.Windows.Forms, System.Drawing
                [System.Windows.Forms.Application]::EnableVisualStyles()
                $form = [System.Windows.Forms.Form]::new()
                $form.Text = $title
                $form.FormBorderStyle = if ($captioned) { 'Sizable' } else { 'None' }
                $form.StartPosition = 'Manual'
                $form.Bounds = [System.Drawing.Rectangle]::new($left, $top, $width, $height)
                $form.BackColor = [System.Drawing.Color]::Black
                $form.KeyPreview = $true
                $form.Add_KeyDown({ if ($_.KeyCode -eq 'Escape') { $form.Close() } })
                $form.Add_Shown({ $state.Handle = $form.Handle })
                $timer = [System.Windows.Forms.Timer]::new()
                $timer.Interval = 100
                $timer.Add_Tick({ if ($state.Close) { $form.Close() } })
                $timer.Start()
                [System.Windows.Forms.Application]::Run($form)
            }
            catch { $state.Error = "$_" }
        })
    foreach ($argument in @($state, $Left, $Top, $Width, $Height, $Title, [bool]$Captioned)) {
        [void]$shell.AddArgument($argument)
    }
    $async = $shell.BeginInvoke()
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while ($state.Handle -eq [IntPtr]::Zero -and -not $state.Error -and $watch.Elapsed.TotalSeconds -lt 10) {
        Start-Sleep -Milliseconds 50
    }
    if ($state.Error -or $state.Handle -eq [IntPtr]::Zero) { throw "the fullscreen probe did not start: $($state.Error)" }
    [pscustomobject]@{ State = $state; Shell = $shell; Runspace = $runspace; Async = $async; Window = [IntPtr]$state.Handle }
}

function Stop-FullscreenProbe($Probe) {
    if ($null -eq $Probe) { return }
    $Probe.State.Close = $true
    [void]$Probe.Async.AsyncWaitHandle.WaitOne(5000)
    $Probe.Shell.Dispose()
    $Probe.Runspace.Dispose()
}
