# For AI assistants: install DJ HADES for someone, or change it

DJ HADES is a free program for making beats, mixing and editing audio. It runs on the person's own computer and needs no account. This page tells you how to
install, check, connect and remove it. **Are you here to change the program itself?** Read [docs/INSIDE.md](docs/INSIDE.md) instead: map, recipes, rules, traps.

## Before you start

- **Ask the person two things.** Is there room for 750 MB to download and 930 MB installed? If not, take the small version (20 MB, 70 MB installed):
  choir, piano, strings, brass, organ, guitar and percussion stay silent in it, and its files have `-klein` in the name, as in `DJ-HADES-windows-klein.zip`.
  And do you get access to the running program (see "Connect yourself")?
- **Make sure it is not running.** If `http://127.0.0.1:7788/laufzeit` answers, ask the person to close DJ HADES. Do not end it yourself: music may be playing.
- **The program is not signed.** If Windows or macOS blocks it, stop and tell the person. Do not switch off or bypass a protection.

Run each block in one shell. It downloads the newest version, compares the checksum and unpacks it. The last command starts DJ HADES with sound: on
Windows and Mac in its own window, on Linux in the browser, where Ctrl+C in the terminal quits. Leave it out to check quietly first.

## Windows 10 or 11, 64-bit (PowerShell, no administrator)

```powershell
$url = 'https://github.com/Bot-Gerald/djhades/releases/latest/download'; $file = 'DJ-HADES-windows.zip'; $apps = "$env:LOCALAPPDATA\Programs"
mkdir -Force $apps, "$env:TEMP\djhades" | Out-Null; cd "$env:TEMP\djhades"
curl.exe -fL --remote-name-all "$url/$file" "$url/SHA256SUMS.txt"
$sum = ((Select-String -SimpleMatch "  $file" SHA256SUMS.txt).Line -split ' ')[0]
if ((Get-FileHash $file).Hash -eq $sum) {
  & "$env:SystemRoot\System32\tar.exe" -xf $file -C $apps
  $link = (New-Object -ComObject WScript.Shell).CreateShortcut("$env:APPDATA\Microsoft\Windows\Start Menu\Programs\DJ HADES.lnk")
  $link.TargetPath = "$apps\DJ HADES\DJ HADES.exe"; $link.Save()
  Start-Process "$apps\DJ HADES\DJ HADES.exe"
} else { 'Wrong checksum. Stop here.' }
```

## Mac with an M chip, macOS 15 or later

```sh
url=https://github.com/Bot-Gerald/djhades/releases/latest/download; file=DJ-HADES-mac.dmg
mkdir -p ~/Downloads/djhades/disk && cd ~/Downloads/djhades
curl -fL --remote-name-all "$url/$file" "$url/SHA256SUMS.txt"
grep "  $file\$" SHA256SUMS.txt | shasum -a 256 -c && hdiutil attach -nobrowse -readonly -mountpoint "$PWD/disk" "$file" &&
  cp -R "disk/DJ HADES.app" /Applications/ && hdiutil detach "$PWD/disk" && open "/Applications/DJ HADES.app"
```

## Linux, x86-64 (Ubuntu 22.04 or comparable, or later)

```sh
url=https://github.com/Bot-Gerald/djhades/releases/latest/download; file=DJ-HADES-linux.tar.gz
mkdir -p ~/Downloads/djhades ~/.local/opt && cd ~/Downloads/djhades
curl -fL --remote-name-all "$url/$file" "$url/SHA256SUMS.txt"
grep "  $file\$" SHA256SUMS.txt | sha256sum -c && tar -xzf "$file" -C ~/.local/opt &&
  cd ~/.local/opt/"DJ HADES" && ./ins-menue.sh && ./hades-engine
```

## Check it without sound or window

```sh
cd ~/.local/opt/"DJ HADES"   # on a Mac: cd "/Applications/DJ HADES.app/Contents/MacOS"
HADES_STUMM=1 HADES_FENSTER=0 ./hades-engine > /dev/null 2>&1 & pid=$!
curl -fsS --retry 30 --retry-delay 1 --retry-connrefused http://127.0.0.1:7788/laufzeit | grep -oE '"(engineVersion|executable|legacy)":[^,]*'
kill $pid
```
```powershell
$env:HADES_STUMM = 1; $env:HADES_FENSTER = 0; $run = Start-Process "$env:LOCALAPPDATA\Programs\DJ HADES\DJ HADES.exe" -PassThru
curl.exe -fsS --retry 30 --retry-delay 1 --retry-connrefused http://127.0.0.1:7788/laufzeit | ConvertFrom-Json | Format-List engineVersion, executable, legacy
Stop-Process -Id $run.Id; Remove-Item Env:HADES_STUMM, Env:HADES_FENSTER
```

It works if `legacy` is false and `executable` is the file you installed. The sounds are there if the folder `klangbaenke` next to the program (on a
Mac: `/Applications/DJ HADES.app/Contents/Resources/klangbaenke`) has nine folders. Then delete the download folder.

## Connect yourself, if the person wants it

`hades-mcp` lies next to the program and lets you work in the running DJ HADES over MCP. Ask which rights you get: `lesen` (look and measure, change
nothing) or `lesen,analysieren,bearbeiten,spielen` (work along). Without an answer, take `lesen`. [docs/AGENT.md](docs/AGENT.md) has the
entry for your client, all rights and all limits. Put in your own path.

## Update and remove

Close DJ HADES, then delete the program: `%LOCALAPPDATA%\Programs\DJ HADES` and its shortcut; `/Applications/DJ HADES.app`; or, after
`./ins-menue.sh weg`, `~/.local/opt/DJ HADES`. To update, run the block again. To remove it for good, also take `hades-mcp` out of your client.
**The person's work stays:** projects and settings in `%LOCALAPPDATA%\DJ HADES`, `~/Library/Application Support/DJ HADES` or
`~/.local/share/dj-hades`, recordings in the music folder under `DJ HADES`. Never delete these without a clear yes.
