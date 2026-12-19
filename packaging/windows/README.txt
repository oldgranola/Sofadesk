SofaDesk for Windows

SofaDesk is in the Start menu. Its files:
sofadesk-desktop.exe  The SofaDesk window (the Start menu entry opens this).
sofadeskd.exe         The same service without a window (for a terminal).
sofadesk.exe          The command-line tool (pair, send, press, ...).

Updating
Download the newer SofaDesk-Setup-<version>.exe from the Releases page
(https://github.com/oldgranola/sofadesk/releases) and run it. It closes
SofaDesk, replaces it, and keeps your pairings and settings.

Uninstalling
Settings > Apps > Installed apps > SofaDesk > Uninstall. Pairings and
settings stay in %APPDATA%\sofadesk in case you install again.

Network
The installer allows SofaDesk through Windows Firewall on Private networks.
If your home Wi-Fi is set to Public, the phone can't find this PC: set the
network to Private (Settings > Network & internet > Wi-Fi > your network).

Received files go to Downloads\SofaDesk unless changed in the Settings tab.

Lens and zoom buttons use Windows' built-in Magnifier: Lens opens and closes
it, Zoom in/out change its zoom (while it is closed, they set the zoom it
opens with). No AutoHotkey or PowerToys needed.

Start when you sign in: tick the box in the installer (run it again to
change it).
