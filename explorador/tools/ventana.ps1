# Opens the real window on GitHub's Windows, uses it with mouse and keyboard and
# saves what is on screen. Arguments: the program and the folder for the pictures.
param([string]$Exe, [string]$Out)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class U {
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, int d, IntPtr e);
  [DllImport("user32.dll")] public static extern void keybd_event(byte k, byte s, uint f, IntPtr e);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
}
"@
New-Item -ItemType Directory -Force $Out | Out-Null
function Shot($name) {
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $m = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  [System.Drawing.Graphics]::FromImage($m).CopyFromScreen(0, 0, 0, 0, $m.Size)
  $m.Save("$Out/$name.png")
}
function Check($ok, $what) { if (-not $ok) { Shot "error"; throw $what }; "Bien: $what" }
function Move-To($x, $y) { [U]::SetCursorPos($x, $y) | Out-Null; Start-Sleep -Milliseconds 40 }
function Button($f) { [U]::mouse_event($f, 0, 0, 0, [IntPtr]::Zero); Start-Sleep -Milliseconds 60 }

$dir = Join-Path $env:TEMP "sharkfiles-ventana"
Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force "$dir/Destino" | Out-Null
$pic = New-Object System.Drawing.Bitmap 640, 400
$g = [System.Drawing.Graphics]::FromImage($pic); $g.Clear([System.Drawing.Color]::SteelBlue)
$g.FillEllipse([System.Drawing.Brushes]::Moccasin, 380, 60, 120, 120)
$pic.Save("$dir/foto.png")
Set-Content "$dir/guion.txt" "Una prueba con la ventana de verdad." -Encoding utf8

$data = Join-Path $env:APPDATA "KyoSumiVT\SharkFiles"
New-Item -ItemType Directory -Force $data | Out-Null
Set-Content "$data/ajustes.toml" "ventana = [10, 10, 970, 690]`nsin_instalar = true"

$p = Start-Process $Exe -ArgumentList $dir -PassThru
Start-Sleep 4
Check (-not $p.HasExited) "la ventana se abre"
$p.Refresh(); $h = $p.MainWindowHandle
Check ($h -ne [IntPtr]::Zero) "la ventana es visible"
[U]::SetForegroundWindow($h) | Out-Null
Shot "20-ventana"

# The grid starts at (244, 116) in the window and has six columns here.
$y = 10 + 116 + 50
$c = 10 + 244 + 59; $step = 118
Move-To ($c + $step) $y; Button 2; Button 4; Start-Sleep -Milliseconds 300
[System.Windows.Forms.SendKeys]::SendWait(" "); Start-Sleep 1
Shot "21-espacio"
[System.Windows.Forms.SendKeys]::SendWait("^c"); Start-Sleep 1
Check ([System.Windows.Forms.Clipboard]::ContainsImage()) "otra aplicación puede pegar la imagen"
Check ([System.Windows.Forms.Clipboard]::GetImage().Width -eq 640) "la imagen pegada tiene su tamaño"
[System.Windows.Forms.SendKeys]::SendWait(" "); Start-Sleep -Milliseconds 400

# Drag the text into the folder.
function Drag-Text {
  Move-To ($c + 2 * $step) $y; Button 2
  foreach ($i in 1..20) { Move-To ($c + 2 * $step - $i * $step / 10) ($y + ($i % 2)) }
  Start-Sleep -Milliseconds 300; Shot "22-arrastrar"; Button 4
  Start-Sleep 2
}
Drag-Text
Check (Test-Path "$dir/Destino/guion.txt") "arrastrar mueve"
[System.Windows.Forms.SendKeys]::SendWait("^z"); Start-Sleep 2
Shot "22b-deshecho"
Check ((Test-Path "$dir/guion.txt") -and -not (Test-Path "$dir/Destino/guion.txt")) "Ctrl+Z lo devuelve"
Drag-Text
Check (Test-Path "$dir/Destino/guion.txt") "arrastrar a una carpeta mueve el archivo"
Check (-not (Test-Path "$dir/guion.txt")) "el archivo movido no queda repetido"

# A second start goes to the same window.
$q = Start-Process $Exe -ArgumentList "$dir\Destino" -PassThru
Check ($q.WaitForExit(5000)) "una segunda copia no se queda abierta"
Start-Sleep 1
[U]::ShowWindow($h, 3) | Out-Null; Start-Sleep 1
Shot "23-maximizada"
# That folder came in a new tab: the files are a bit lower from now on.
$y += 32
[U]::ShowWindow($h, 9) | Out-Null; Start-Sleep 5

# A video and a song in the quick view.
function Area {
  $m = New-Object System.Drawing.Bitmap 120, 120
  [System.Drawing.Graphics]::FromImage($m).CopyFromScreen(435, 180, 0, 0, $m.Size)
  $s = New-Object System.IO.MemoryStream; $m.Save($s, [System.Drawing.Imaging.ImageFormat]::Bmp)
  [Convert]::ToBase64String([System.Security.Cryptography.SHA256]::HashData($s.ToArray()))
}
function Key($k) { [System.Windows.Forms.SendKeys]::SendWait($k) }
function Free($f) { try { [IO.File]::Open($f, "Open", "ReadWrite", "None").Close(); $true } catch { $false } }
$mp4 = "$dir\Destino\prueba.mp4"; $wav = "$dir\Destino\tono.wav"
Copy-Item "$PSScriptRoot/prueba.mp4" $mp4
$n = 64000
$b = New-Object System.IO.BinaryWriter ([IO.File]::Create($wav))
$b.Write([Text.Encoding]::ASCII.GetBytes("RIFF")); $b.Write([int](36 + $n)); $b.Write([Text.Encoding]::ASCII.GetBytes("WAVEfmt "))
$b.Write([int]16); $b.Write([int16]1); $b.Write([int16]1); $b.Write([int]8000); $b.Write([int]8000); $b.Write([int16]1); $b.Write([int16]8)
$b.Write([Text.Encoding]::ASCII.GetBytes("data")); $b.Write([int]$n)
$b.Write([byte[]](0..($n - 1) | ForEach-Object { 128 + ($_ % 20) }))
$b.Close(); Start-Sleep 2
[U]::SetForegroundWindow($h) | Out-Null
Move-To ($c + $step) $y; Button 2; Button 4; Start-Sleep -Milliseconds 300
Key " "; Start-Sleep 2; Shot "23b-video-sin-empezar"
Move-To 495 240; Button 2; Button 4; Start-Sleep 3
Shot "23c-video"
$one = Area; Start-Sleep -Milliseconds 700; $two = Area
Check ($one -ne $two) "el video se mueve"
Key "p"; Start-Sleep 1; $one = Area; Start-Sleep -Milliseconds 700; $two = Area
Check ($one -eq $two) "la P lo pausa"
Key "+{RIGHT}"; Start-Sleep 1; Shot "23d-video-en-pausa"
Check ((Area) -ne $two) "se puede adelantar en pausa"
Key " "; Start-Sleep 1; Shot "23e-cerrado"
Check (Free $mp4) "al cerrar la vista, el video queda libre"
Move-To ($c + 2 * $step) $y; Button 2; Button 4; Start-Sleep -Milliseconds 300
Key " "; Start-Sleep 1; Key "p"; Start-Sleep 2; Shot "23f-audio"
# GitHub's machine has no sound: the app has to say so, and not wait for ever.
Start-Sleep 3; Shot "23g-sin-sonido"
Key " "; Start-Sleep 1
Check (Free $wav) "al cerrar la vista, el audio queda libre"

# A zip with a file that is already here: Windows asks before replacing it.
$z = "$dir\zip"; New-Item -ItemType Directory $z | Out-Null
Set-Content "$z/guion.txt" "La del zip" -Encoding utf8
Compress-Archive "$z/guion.txt" "$dir\Destino\muestra.zip"; Start-Sleep 2
function Menu-Item($dy) {
  Move-To ($c + $step) $y; Button 8; Button 16; Start-Sleep 1
  Move-To ($c + $step + 40) ($y + $dy); Start-Sleep -Milliseconds 300
}
Menu-Item 127; Shot "23h-menu-zip"; Button 2; Button 4; Start-Sleep 3
Shot "23i-ya-existe"
Check (-not (Test-Path "$dir/Destino/muestra")) "extraer aquí no crea carpeta"
Key "{ESC}"; Start-Sleep 2; Shot "23j-cancelado"
Check ((Get-Content "$dir/Destino/guion.txt") -like "Una prueba*") "no reemplaza sin preguntar"
Check (-not (Get-ChildItem "$dir/Destino" -Force -Filter ".sharkfiles*")) "no deja restos al cancelar"
Menu-Item 159; Button 2; Button 4; Start-Sleep 3
Check ((Get-Content "$dir/Destino/muestra/guion.txt") -eq "La del zip") "extrae en su carpeta"
Shot "23k-extraido"
Start-Sleep 3

# A USB drive, made with a disk in a file: it appears on its own and leaves with its button.
$vhd = "$env:TEMP\sharkfiles.vhd"; Remove-Item $vhd -Force -ErrorAction SilentlyContinue
@"
create vdisk file="$vhd" maximum=64 type=expandable
select vdisk file="$vhd"
attach vdisk
create partition primary
format fs=fat32 label=CLIPS quick
assign letter=V
"@ | Set-Content "$env:TEMP/usb.txt"
diskpart /s "$env:TEMP/usb.txt" | Select-Object -Last 2
Start-Sleep 4; Check (Test-Path "V:\") "la memoria de prueba está puesta"
[U]::SetForegroundWindow($h) | Out-Null; Start-Sleep 1
Shot "23l-memoria-conectada"
$q = Start-Process $Exe -ArgumentList "V:\" -PassThru; $q.WaitForExit(5000) | Out-Null
Start-Sleep 2; Shot "23m-dentro-de-la-memoria"
# Its button, in the last row of the side.
Move-To (10 + 193) (10 + 654); Button 2; Button 4; Start-Sleep 8
Shot "23n-memoria-expulsada"
Check (-not (Test-Path "V:\")) "el botón la expulsa"
Remove-Item $vhd -Force -ErrorAction SilentlyContinue
Start-Sleep 3

$p.Refresh(); $a = $p.TotalProcessorTime.TotalMilliseconds
Start-Sleep 10
$p.Refresh(); $b = $p.TotalProcessorTime.TotalMilliseconds
"En reposo: {0:N0} ms de procesador en 10 s, {1:N0} MB de memoria privada" -f ($b - $a), ($p.PrivateMemorySize64 / 1MB)
Check (($b - $a) -lt 200) "en reposo no trabaja"

# The switch: Ajustes, and then SharkFiles in its last row.
# Windows keeps notes of its own under Classes, so only the keys we touch count.
function Reg-State {
  $k = "Classes\Directory", "Classes\Drive", "Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}", "KyoSumiVT"
  ($k | ForEach-Object { "== $_"; & reg query "HKCU\Software\$_" /s 2>&1 | ForEach-Object { "$_" } }) -join "`n"
}
$before = Reg-State
$copy = Join-Path $env:LOCALAPPDATA "KyoSumiVT\SharkFiles\SharkFiles.exe"
[U]::SetForegroundWindow($h) | Out-Null
$right = 10 + 970
Move-To ($right - 160) (10 + 27); Button 2; Button 4; Start-Sleep 1
Shot "24-ajustes"
Move-To ($right - 130) (10 + 58 + 407); Button 2; Button 4; Start-Sleep 2
Shot "25-predeterminado"
Check (Test-Path $copy) "la copia queda en su sitio fijo"
$p.CloseMainWindow() | Out-Null
Check ($p.WaitForExit(5000)) "se cierra bien"

function Open-One { Get-Process SharkFiles -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $copy } }
function Close-One { Open-One | ForEach-Object { $_.CloseMainWindow() | Out-Null; $_.WaitForExit(5000) | Out-Null } }
function Last { (Select-String -Path "$data/ajustes.toml" -Pattern "^ultima").Line }
Start-Process $dir; Start-Sleep 4
Check (Open-One) "una carpeta se abre en SharkFiles"
Shot "26-carpeta"; Close-One
Check ((Last) -like "*sharkfiles-ventana*") "se abre en esa carpeta"
Start-Process "C:\"; Start-Sleep 4
Check (Open-One) "un disco se abre en SharkFiles"
Close-One
Check ((Last) -match "C:\\+['""]$") "se abre en ese disco"
function Win-E {
  [U]::keybd_event(0x5B, 0, 0, [IntPtr]::Zero); [U]::keybd_event(0x45, 0, 0, [IntPtr]::Zero)
  [U]::keybd_event(0x45, 0, 2, [IntPtr]::Zero); [U]::keybd_event(0x5B, 0, 2, [IntPtr]::Zero); Start-Sleep 5
}
Win-E; Shot "27-win-e"
Check (Open-One) "Win+E abre SharkFiles"
Close-One

$q = Start-Process $Exe -ArgumentList "--predeterminado", "no" -Wait -PassThru
Check ($q.ExitCode -eq 0) "se puede apagar"
$after = Reg-State
if ($after -ne $before) { "Antes:"; $before; "Después:"; $after }
Check ($after -eq $before) "al apagarlo, el registro queda como estaba"
Start-Process $dir; Start-Sleep 4
Check (-not (Open-One)) "las carpetas vuelven al Explorador de Windows"
Win-E; Shot "28-apagado"
Check (-not (Open-One)) "Win+E vuelve al Explorador de Windows"

# Installing: the first start asks, and the button in the middle says yes.
$apps = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\SharkFiles"
$link = Join-Path ([Environment]::GetFolderPath("Programs")) "SharkFiles.lnk"
$down = "$dir/Descargado.exe"; Copy-Item $Exe $down
Set-Content "$data/ajustes.toml" "ventana = [10, 10, 970, 690]"
$p = Start-Process $down -PassThru; Start-Sleep 3
$p.Refresh(); [U]::SetForegroundWindow($p.MainWindowHandle) | Out-Null; Start-Sleep 1
Shot "30-primera-vez"
Move-To (10 + 485 + 110) (10 + 345 + 126); Button 2; Button 4
Check ($p.WaitForExit(8000)) "la descargada se cierra al instalar"
Start-Sleep 3; Shot "31-instalado"
Check (Open-One) "se abre la copia instalada"
Check (Test-Path $link) "está en el menú Inicio"
$item = (New-Object -ComObject Shell.Application).NameSpace("shell:AppsFolder").Items() | Where-Object { $_.Name -eq "SharkFiles" }
Check ($item) "Windows la cuenta entre las aplicaciones"
Check ((Get-ItemProperty $apps).DisplayName -eq "SharkFiles") "sale en la lista de apps instaladas"
Close-One
Remove-Item $down
Start-Process "shell:AppsFolder\$($item.Path)"; Start-Sleep 4
Check (Open-One) "se abre desde la lista de aplicaciones, ya sin el archivo descargado"
$q = Start-Process $copy -ArgumentList "--predeterminado", "si" -Wait -PassThru
Check ($q.ExitCode -eq 0) "se puede hacer predeterminada estando instalada"
# With its window open, as from Windows' own list.
$q = Start-Process $copy -ArgumentList "--desinstalar", "--silencio" -Wait -PassThru
Check ($q.ExitCode -eq 0) "se desinstala"
Check (-not (Test-Path $copy) -and -not (Test-Path $link) -and -not (Test-Path $apps)) "no deja el programa ni el acceso"
Check ((Reg-State) -eq $before) "al desinstalar, el registro queda como estaba"
Check (Test-Path "$data/ajustes.toml") "los ajustes se conservan"

Get-Content "$data/ajustes.toml" | Select-Object -First 14
if (Test-Path "$data/registro.log") { Get-Content "$data/registro.log" -Encoding utf8 }
Remove-Item $dir, $data -Recurse -Force
# `reg query` leaves an error code behind when a key does not exist, as expected here.
exit 0
