using namespace System.Windows.Automation

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

function Wait-LatticeControl {
    param([System.Diagnostics.Process]$App, [string]$Name)
    $condition = [PropertyCondition]::new([AutomationElement]::NameProperty, $Name)
    $timer = [System.Diagnostics.Stopwatch]::StartNew()
    while ($timer.Elapsed.TotalSeconds -lt 35) {
        $App.Refresh()
        if ($App.HasExited) { throw "Task picker exited before exposing $Name" }
        if ($App.MainWindowHandle -ne [IntPtr]::Zero) {
            $root = [AutomationElement]::FromHandle($App.MainWindowHandle)
            $control = $root.FindFirst([TreeScope]::Descendants, $condition)
            if ($null -ne $control) { return $control }
        }
        Start-Sleep -Milliseconds 100
    }
    throw "UI Automation could not find $Name"
}

$app = Start-Process -FilePath '.\target\release\examples\task_picker.exe' -NoNewWindow -PassThru
try {
    $field = Wait-LatticeControl $app 'Test passphrase'
    if (-not $field.Current.IsPassword) { throw 'Passphrase field lost password semantics' }
    $button = Wait-LatticeControl $app 'Advance status'
    $null = Wait-LatticeControl $app 'Status: Open'
    $button.GetCurrentPattern([InvokePattern]::Pattern).Invoke()
    $null = Wait-LatticeControl $app 'Status: Review'
} finally {
    if (-not $app.HasExited) {
        $null = $app.CloseMainWindow()
        if (-not $app.WaitForExit(5000)) { $app.Kill() }
    }
    $app.Dispose()
}
