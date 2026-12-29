' Runs a command line with a hidden window and waits for it.
' Usage: wscript //nologo //B run-hidden.vbs "cmd /c powershell ... > out.txt 2>&1"
Set sh = CreateObject("WScript.Shell")
code = sh.Run(WScript.Arguments(0), 0, True)
WScript.Quit code
