-- Source for "Azul Guitar Studio.app". Rebuild it with:
--   osacompile -o "Azul Guitar Studio.app" launcher.applescript
on run
	set here to do shell script "dirname " & quoted form of POSIX path of (path to me)
	set r to do shell script "/bin/sh " & quoted form of (here & "/launch.sh")
	if r is not "ok" then display dialog r with title "Azul Guitar Studio" buttons {"OK"} default button 1 with icon caution
end run
