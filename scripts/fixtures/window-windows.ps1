# Read only the window owned by the installed smoke-test process.
param([int]$ChildId)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$process = Get-Process -Id $ChildId
$deadline = [DateTime]::UtcNow.AddSeconds(20)
while ([DateTime]::UtcNow -lt $deadline) {
    Start-Sleep -Milliseconds 300
    $process.Refresh()
    if ($process.HasExited) { throw 'Molt exited before UI Automation could inspect it' }
    if (!$process.MainWindowHandle.ToInt64()) { continue }
    $root = [Windows.Automation.AutomationElement]::FromHandle($process.MainWindowHandle)
    if ($root.Current.ProcessId -ne $ChildId) { throw 'Unexpected window owner' }
    $nodes = $root.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
    $buttons = @($nodes | Where-Object { $_.Current.ControlType -eq [Windows.Automation.ControlType]::Button } | ForEach-Object { $_.Current.Name })
    $names = @($nodes | ForEach-Object { $_.Current.Name })
    if ('Message' -in $names -and 'Set up models' -in $buttons -and 'Explore files' -in $buttons -and 'Not now' -in $buttons) {
        if (!$process.CloseMainWindow()) { throw 'Molt rejected window close' }
        Write-Host 'PASS Windows UI Automation: Message and first-run buttons'
        exit 0
    }
}
throw 'Missing first-run controls in Windows UI Automation'
