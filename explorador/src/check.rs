//! Checks that need real Windows, run by GitHub on every change:
//! `--probar` does real copies, moves, renames and clipboard work in a temporary
//! folder, and `--captura <folder>` draws the app's screens to PNG files.
//! They never touch the user's settings nor any folder but their own.

use crate::app::{Act, App, Panel, Shown};
use crate::gfx::Gfx;
use crate::model::Sort;
use crate::ops::{self, Op};
use crate::settings::{self, Settings};
use crate::shell;
use crate::worker::{self, Mail, Pixels};
use crate::zips;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Result};

pub fn main(args: &[String]) -> i32 {
    let root = std::env::temp_dir().join(format!("sharkfiles-prueba-{}", std::process::id()));
    let r = match args[0].as_str() {
        "--probar" => test(&root),
        "--captura" => {
            let out = PathBuf::from(args.get(1).map_or("capturas", |s| s));
            shots(&root, &out)
        }
        _ => Err("Opción desconocida".into()),
    };
    let _ = std::fs::remove_dir_all(&root);
    match r {
        Ok(()) => 0,
        Err(e) => {
            // Windowed programs have no console: leave it where the CI looks.
            let _ = std::fs::write("sharkfiles-error.txt", e.to_string());
            1
        }
    }
}

type Outcome = std::result::Result<(), Box<dyn std::error::Error>>;

fn ensure(ok: bool, what: &str) -> Outcome {
    if ok { Ok(()) } else { Err(what.into()) }
}

/// A simple landscape, different for each seed.
fn picture(w: u32, h: u32, seed: usize) -> Pixels {
    let sets = [
        [0x24405F, 0x4E86B8, 0xF4D9A0],
        [0x3D2F5C, 0x7B62B5, 0xF2B8C6],
        [0x4A2B35, 0xA9596B, 0xF6C78A],
        [0x1F4A4C, 0x4C9A8E, 0xEDE6B4],
    ];
    let c = sets[seed % 4];
    let mut data = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let hill = 0.68 + 0.12 * (fx * 7.0 + seed as f32).sin();
            let sun = (fx - 0.68).hypot((fy - 0.3) * h as f32 / w as f32) < 0.09;
            let v: u32 = if fy > hill {
                c[1]
            } else if sun {
                c[2]
            } else {
                c[0]
            };
            data.extend([v as u8, (v >> 8) as u8, (v >> 16) as u8, 255]);
        }
    }
    Pixels { w, h, data }
}

fn save_png(p: &Pixels, file: &Path) -> Result<()> {
    unsafe {
        let f: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let s = f.CreateStream()?;
        s.InitializeFromFilename(&HSTRING::from(file), GENERIC_WRITE.0)?;
        let e = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        e.Initialize(&s, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        e.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or(E_FAIL)?;
        frame.Initialize(None)?;
        frame.SetSize(p.w, p.h)?;
        let mut format = GUID_WICPixelFormat32bppBGRA;
        frame.SetPixelFormat(&mut format)?;
        frame.WritePixels(p.h, p.w * 4, &p.data)?;
        frame.Commit()?;
        e.Commit()
    }
}

/// The folders of the approved design, with real pictures inside.
fn sample(root: &Path) -> std::io::Result<PathBuf> {
    let videos = root.join("Videos");
    let folders: [(&str, usize); 6] = [
        ("El caso del flan", 2),
        ("Tráiler de Twitch", 1),
        ("Miniaturas", 3),
        ("Clips de stream", 2),
        ("Música", 0),
        ("Puñalada", 1),
    ];
    for (i, (name, n)) in folders.into_iter().enumerate() {
        let d = videos.join(name);
        std::fs::create_dir_all(&d)?;
        for j in 0..n {
            let _ = save_png(
                &picture(320, 200, i + j),
                &d.join(format!("imagen_{j}.png")),
            );
        }
        if name == "Música" {
            std::fs::write(d.join("tema_principal.wav"), [0u8; 2000])?;
            std::fs::write(d.join("tema_corto.wav"), [0u8; 2000])?;
        }
    }
    std::fs::create_dir_all(videos.join("Carpeta nueva y vacía"))?;
    for (i, n) in ["fondo_escena.png", "poster_final.png", "miniatura_10.png"]
        .into_iter()
        .enumerate()
    {
        let _ = save_png(&picture(1600, 900, i), &videos.join(n));
    }
    let _ = save_png(&picture(600, 1000, 3), &videos.join("miniatura_2.png"));
    std::fs::write(videos.join("voz_final.wav"), vec![0u8; 3 << 20])?;
    std::fs::write(videos.join("guion.txt"), SCRIPT)?;
    std::fs::write(videos.join("proyecto.zip"), vec![1u8; 40_000])?;
    let _ = save_png(
        &picture(900, 500, 2),
        &videos.join("captura con un nombre larguísimo que no cabe ni en dos líneas.png"),
    );
    let d = root.join("Descargas");
    std::fs::create_dir_all(&d)?;
    let _ = save_png(&picture(800, 600, 1), &d.join("referencia_pose.png"));
    std::fs::write(d.join("notas_video.txt"), "Notas del video\n")?;
    std::fs::write(d.join("efecto_puerta.wav"), vec![0u8; 90_000])?;
    Ok(videos)
}

const SCRIPT: &str = "Guion de prueba\r\n\r\nEscena 1. La cocina, de noche.\r\n\r\nAlguien abre la nevera muy despacio. La luz ilumina un plato vacío.\r\n\r\n—¿Quién se comió el flan?\r\n\r\nSilencio. Una cucharita cae al suelo y rueda hasta la puerta.\r\n\r\nEscena 2. El salón.\r\n\r\nTres sospechosos, un sofá y ninguna explicación convincente. Este párrafo es más largo a propósito para comprobar que las líneas se ajustan al ancho de la vista rápida sin cortar las palabras.\r\n";

/// Lets messages and results arrive.
fn pump() {
    unsafe {
        let mut m = MSG::default();
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    std::thread::sleep(Duration::from_millis(10));
}

struct Stage {
    app: App,
}

impl Stage {
    fn new(size: (f32, f32), scale: f32) -> Result<Stage> {
        let hwnd = crate::window::create()?;
        let (tx, rx) = std::sync::mpsc::channel();
        let gfx = Rc::new(Gfx::new()?);
        let mut app = App::new(hwnd, gfx, scale, Mail::new(hwnd, tx), rx)?;
        app.set = Settings {
            tema: "oscuro".into(),
            color: "#7CC6FE".into(),
            ..Default::default()
        };
        app.test = true;
        app.size = size;
        app.apply_theme();
        Ok(Stage { app })
    }

    /// One frame, off screen.
    fn frame(&mut self) -> Result<Pixels> {
        let kit = self.app.kit.clone();
        let (w, h) = (
            (self.app.size.0 * self.app.scale) as u32,
            (self.app.size.1 * self.app.scale) as u32,
        );
        let size = D2D_SIZE_U {
            width: w,
            height: h,
        };
        let props = |o| D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: o,
            ..Default::default()
        };
        unsafe {
            let dc = &kit.dc;
            let target = dc.CreateBitmap(size, None, 0, &props(D2D1_BITMAP_OPTIONS_TARGET))?;
            dc.SetTarget(&target);
            dc.BeginDraw();
            dc.SetTransform(&windows_numerics::Matrix3x2::scale(
                self.app.scale,
                self.app.scale,
            ));
            self.app.paint();
            let r = dc.EndDraw(None, None);
            dc.SetTarget(None);
            r?;
            let copy = dc.CreateBitmap(
                size,
                None,
                0,
                &props(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW),
            )?;
            copy.CopyFromBitmap(None, &target, None)?;
            let m = copy.Map(D2D1_MAP_OPTIONS_READ)?;
            let mut data = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h {
                let row = m.bits.add((y * m.pitch) as usize);
                data.extend_from_slice(std::slice::from_raw_parts(row, w as usize * 4));
            }
            copy.Unmap()?;
            Ok(Pixels { w, h, data })
        }
    }

    /// Draws until everything asked for has arrived.
    fn settle(&mut self) -> std::result::Result<Pixels, Box<dyn std::error::Error>> {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            let p = self.frame()?;
            for _ in 0..6 {
                pump();
            }
            self.app.receive();
            if self.app.settled() && self.app.running == 0 {
                self.frame()?;
                if self.app.settled() {
                    return Ok(self.frame()?);
                }
            }
            if Instant::now() > end {
                drop(p);
                return Err("Las miniaturas o la carpeta no llegaron a tiempo".into());
            }
        }
    }

    fn shot(&mut self, out: &Path, name: &str) -> Outcome {
        let p = self.settle()?;
        save_png(&p, &out.join(format!("{name}.png")))?;
        Ok(())
    }

    fn key(&mut self, k: VIRTUAL_KEY) {
        self.app.press_key(k, false, false, false);
    }
    fn ctrl(&mut self, k: VIRTUAL_KEY) {
        self.app.press_key(k, true, false, false);
    }

    fn write(&mut self, s: &str) {
        for c in s.chars() {
            self.app.typed(c);
        }
    }

    /// Selects a file by name.
    fn pick(&mut self, name: &str) -> Outcome {
        let p = &mut self.app.panes[self.app.active];
        let i = p
            .shown
            .iter()
            .position(|e| e.name == name)
            .ok_or_else(|| format!("No veo «{name}» en la carpeta"))?;
        p.sel.only(i);
        Ok(())
    }

    /// Opens the menu of a file.
    fn menu(&mut self, name: &str) -> Outcome {
        self.pick(name)?;
        self.settle()?;
        let i = self.app.panes[self.app.active].shown.iter();
        let i = i.take_while(|e| e.name != name).count();
        let r = self
            .app
            .hits
            .iter()
            .find(|h| h.1 == Act::Item(self.app.active, i))
            .ok_or_else(|| format!("No está dibujado «{name}»"))?
            .0;
        self.app.right_click(r.left + 60.0, r.top + 40.0);
        self.settle()?;
        Ok(())
    }

    /// Picks an option of the menu of a file and waits until it is done.
    fn choose(&mut self, name: &str, label: &str) -> Outcome {
        self.menu(name)?;
        let i = match &self.app.panel {
            Panel::Menu { items, .. } => items.iter().position(|m| m.label == label),
            _ => None,
        };
        let i = i.ok_or_else(|| format!("El menú no trae «{label}»"))?;
        self.click(&Act::Menu(i))?;
        self.settle()?;
        Ok(())
    }

    /// Clicks in the middle of what does `a`.
    fn click(&mut self, a: &Act) -> Outcome {
        let r = self
            .app
            .hits
            .iter()
            .rev()
            .find(|h| &h.1 == a)
            .ok_or_else(|| format!("No veo el botón {a:?}"))?
            .0;
        let (x, y) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
        self.app.mouse_down(x, y);
        self.app.mouse_up();
        Ok(())
    }
}

/// Makes a file or folder older.
fn age(p: &Path, by: Duration) -> std::io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    // Folders only open with FILE_FLAG_BACKUP_SEMANTICS.
    std::fs::File::options()
        .write(true)
        .custom_flags(0x0200_0000)
        .open(p)?
        .set_modified(std::time::SystemTime::now() - by)
}

fn shots(root: &Path, out: &Path) -> Outcome {
    std::fs::create_dir_all(out)?;
    let videos = sample(root)?;
    let mut s = Stage::new((1360.0, 850.0), 1.0)?;
    s.app.set.fijadas = vec![videos.join("El caso del flan"), videos.join("Puñalada")];
    s.app.set.de_paso = vec![root.join("Descargas").join("referencia_pose.png")];
    s.app.go(0, videos.clone(), false);
    s.settle()?;
    s.pick("fondo_escena.png")?;
    s.shot(out, "01-cuadricula")?;

    s.key(VK_SPACE);
    s.shot(out, "02-vista-rapida-imagen")?;
    s.ctrl(VK_C);
    s.settle()?;
    s.shot(out, "03-imagen-copiada")?;
    s.key(VK_SPACE);
    s.app.toast = None;
    s.pick("guion.txt")?;
    s.key(VK_SPACE);
    s.settle()?;
    if let Some(q) = &mut s.app.quick {
        q.sel = (17, 120);
    }
    s.shot(out, "04-vista-rapida-texto")?;
    s.key(VK_ESCAPE);
    s.pick("El caso del flan")?;
    s.key(VK_SPACE);
    s.shot(out, "05-vista-rapida-carpeta")?;
    s.key(VK_ESCAPE);

    s.settle()?;
    let r = s
        .app
        .hits
        .iter()
        .find(|h| matches!(h.1, Act::Item(0, 0)))
        .ok_or("No hay archivos dibujados")?
        .0;
    s.app.right_click(r.left + 70.0, r.top + 60.0);
    s.shot(out, "06-menu")?;
    s.key(VK_ESCAPE);
    let items = [videos.join("Miniaturas"), videos.join("guion.txt")];
    let (_, f) = zips::new_zip(&videos, "Para el editor")?;
    zips::pack(&items, &f, &mut |_, _| true).map_err(|e| e.text())?;
    drop(f);
    s.app.go(0, videos.clone(), false);
    s.settle()?;
    s.menu("Para el editor.zip")?;
    s.shot(out, "06b-menu-zip")?;
    s.key(VK_ESCAPE);
    s.key(VK_SPACE);
    s.shot(out, "06c-vista-rapida-zip")?;
    s.key(VK_ESCAPE);
    s.app.panel = Panel::Look;
    s.shot(out, "07-aspecto")?;
    s.app.panel = Panel::FolderLook(videos.join("El caso del flan"));
    s.shot(out, "08-color-y-simbolo")?;
    s.app.panel = Panel::Install;
    s.shot(out, "07b-instalar")?;
    s.app.panel = Panel::None;
    s.app.set.iconos = settings::ICONS.0;
    s.shot(out, "08b-iconos-minimos")?;
    s.app.set.iconos = settings::ICONS.1;
    s.shot(out, "08c-iconos-maximos")?;
    s.app.set.iconos = Settings::default().iconos;

    s.pick("poster_final.png")?;
    s.key(VK_F2);
    s.shot(out, "09-renombrar")?;
    s.key(VK_ESCAPE);
    s.app.set.vista = "lista".into();
    s.ctrl(VK_A);
    s.shot(out, "10-lista")?;
    s.app.set.vista = "cuadricula".into();
    s.app.set.dos_carpetas = true;
    s.app.go(1, root.join("Descargas"), false);
    s.pick("guion.txt")?;
    s.shot(out, "11-dos-carpetas")?;
    s.app.size = (970.0, 690.0);
    s.settle()?;
    s.click(&Act::SortMenu)?;
    s.shot(out, "11b-menu-orden")?;
    s.key(VK_ESCAPE);
    s.app.size = (1360.0, 850.0);
    s.app.set.dos_carpetas = false;
    s.app.go(0, videos.clone(), false);
    s.settle()?;
    s.ctrl(VK_F);
    s.write("im");
    s.shot(out, "17-buscar")?;
    s.app.set.vista = "lista".into();
    s.shot(out, "17b-buscar-lista")?;
    s.app.set.vista = "cuadricula".into();
    s.key(VK_ESCAPE);
    s.key(VK_ESCAPE);
    s.app.weigh(0, root.to_path_buf());
    s.shot(out, "18-que-ocupa-mas")?;
    s.app.go(0, videos.clone(), false);
    s.shot(out, "18b-que-ocupa-mas-dentro")?;
    s.key(VK_ESCAPE);
    s.app.new_tab(0, root.join("Descargas"), false);
    s.app.new_tab(0, videos.join("El caso del flan"), false);
    s.app.drives.push(worker::Drive {
        path: "E:\\".into(),
        free: 12 << 30,
        total: 64 << 30,
        name: "CLIPS".into(),
        eject: true,
    });
    s.shot(out, "19-pestanas-y-usb")?;
    let files = |e: &crate::model::Entry| e.name.ends_with(".png");
    let v = s.app.panes[0].shown.iter().enumerate();
    s.app.panes[0].sel.items = v.filter(|e| files(e.1)).map(|e| e.0).collect();
    s.key(VK_F2);
    s.shot(out, "19b-renombrar-varios")?;
    s.write("Clip");
    s.shot(out, "19c-renombrar-varios-listo")?;
    s.click(&Act::ManyMode(crate::batch::Mode::Replace))?;
    s.write("miniatura_10");
    s.key(VK_TAB);
    s.write("miniatura_2");
    s.shot(out, "19d-renombrar-con-problema")?;
    s.key(VK_ESCAPE);
    s.ctrl(VK_W);
    s.ctrl(VK_W);
    s.app.go(0, videos.clone(), false);
    s.app.drives.pop();
    let day = 86_400;
    for (n, days) in [
        ("poster_final.png", 1),
        ("Miniaturas", 1),
        ("miniatura_2.png", 9),
        ("miniatura_10.png", 9),
        ("voz_final.wav", 45),
        ("El caso del flan", 45),
        ("proyecto.zip", 400),
    ] {
        age(&videos.join(n), Duration::from_secs(days * day))?;
    }
    s.app.go(0, videos.clone(), false);
    s.settle()?;
    s.click(&Act::SortBy(Sort::Date))?;
    s.shot(out, "11c-por-fecha")?;
    s.app.toast = None;
    s.app.set.vista = "lista".into();
    s.shot(out, "11d-por-fecha-lista")?;
    s.app.set.vista = "cuadricula".into();
    s.click(&Act::SortBy(Sort::Kind))?;
    s.shot(out, "11e-por-tipo")?;
    s.click(&Act::SortBy(Sort::Name))?;
    s.app.toast = None;
    s.app.set.tema = "claro".into();
    s.app.apply_theme();
    s.shot(out, "12-claro")?;
    s.app.set.carpetas = "cristal".into();
    s.shot(out, "13-cristal")?;
    s.app.set.carpetas = "cajon".into();
    s.app.set.tema = "oscuro".into();
    s.app.apply_theme();
    s.shot(out, "14-cajon")?;
    s.app.set.carpetas = "asoman".into();
    s.app.size = (680.0, 540.0);
    s.shot(out, "15-pequena")?;
    s.app.size = (1360.0, 850.0);
    s.app.scale = 1.5;
    s.shot(out, "16-escala-150")?;
    Ok(())
}

/// Making and extracting zips, from the menu and the quick view.
fn test_zips(s: &mut Stage, root: &Path) -> Outcome {
    let dir = root.join("Zips");
    let cap = dir.join("Capítulo 1");
    std::fs::create_dir_all(cap.join("vacía"))?;
    std::fs::write(cap.join("guion.txt"), SCRIPT)?;
    let old = std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    std::fs::File::options()
        .write(true)
        .open(cap.join("guion.txt"))?
        .set_modified(old)?;
    s.app.go(0, dir.clone(), false);
    s.settle()?;
    let text = |s: &Stage| s.app.toast.clone().unwrap_or_default();

    s.choose("Capítulo 1", "Comprimir en zip")?;
    let zip = dir.join("Capítulo 1.zip");
    ensure(zip.exists(), &format!("Comprimir falló: {:?}", text(s)))?;
    // As if it had been downloaded.
    let mark = "[ZoneTransfer]\r\nZoneId=3\r\n";
    std::fs::write(dir.join("Capítulo 1.zip:Zone.Identifier"), mark)?;
    std::fs::rename(&cap, dir.join("original"))?;
    s.app.go(0, dir.clone(), false);
    s.settle()?;
    s.choose("Capítulo 1.zip", "Extraer aquí")?;
    let out = cap.join("guion.txt");
    ensure(
        out.exists() && std::fs::read(&out)? == SCRIPT.as_bytes() && cap.join("vacía").is_dir(),
        &format!("Extraer aquí falló: {:?}", text(s)),
    )?;
    ensure(
        std::fs::metadata(&out)?.modified()? == old,
        "Lo extraído no conserva su fecha",
    )?;
    let kept = std::fs::read_to_string(cap.join("guion.txt:Zone.Identifier"));
    ensure(
        kept.is_ok_and(|m| m == mark),
        "Lo extraído pierde la marca de descargado",
    )?;
    std::fs::rename(&cap, dir.join("primera"))?;
    s.app.go(0, dir.clone(), false);
    s.settle()?;
    s.choose("Capítulo 1.zip", "Extraer en su carpeta")?;
    ensure(
        out.exists() && !cap.join("Capítulo 1").exists(),
        "Una carpeta con el nombre del zip quedó repetida dentro",
    )?;

    // Loose files, one of them trying to leave the folder; from the quick view.
    let mut z = zip::ZipWriter::new(std::fs::File::create(dir.join("raro.zip"))?);
    for n in ["suelto.txt", "../../fuera.txt", "C:/fuera.txt", "nul.txt"] {
        z.start_file(n, zip::write::SimpleFileOptions::default())?;
        std::io::Write::write_all(&mut z, b"hola")?;
    }
    z.finish()?;
    s.app.go(0, dir.clone(), false);
    s.settle()?;
    s.pick("raro.zip")?;
    s.key(VK_SPACE);
    s.settle()?;
    let q = s
        .app
        .quick
        .as_ref()
        .map(|q| String::from_utf16_lossy(&q.text));
    ensure(
        q.is_some_and(|t| t.starts_with("4 archivos") && t.contains("suelto.txt")),
        "La vista rápida no dice qué trae el zip",
    )?;
    s.click(&Act::QuickExtract)?;
    s.settle()?;
    let rare = dir.join("raro");
    ensure(
        rare.join("suelto.txt").exists()
            && rare.join("_nul.txt").exists()
            && rare.join("C_/fuera.txt").exists(),
        &format!("Extraer desde la vista rápida falló: {:?}", text(s)),
    )?;
    ensure(
        !root.join("fuera.txt").exists() && !dir.join("fuera.txt").exists(),
        "Un archivo se salió de la carpeta",
    )?;
    ensure(
        text(s).0.contains("sin 1 elemento"),
        "No avisa de lo que dejó fuera",
    )?;

    // A damaged one says so and leaves nothing behind.
    std::fs::write(dir.join("roto.zip"), vec![1u8; 40_000])?;
    s.app.go(0, dir.clone(), false);
    s.settle()?;
    s.choose("roto.zip", "Extraer en su carpeta")?;
    ensure(
        text(s).1 && text(s).0.contains("dañado") && !dir.join("roto").exists(),
        &format!("Un zip dañado no avisa: {:?}", text(s)),
    )?;
    let left = std::fs::read_dir(&dir)?
        .flatten()
        .any(|e| e.file_name().to_string_lossy().starts_with(".sharkfiles"));
    ensure(!left, "Quedó una carpeta temporal")?;
    Ok(())
}

fn test(root: &Path) -> Outcome {
    let videos = sample(root)?;
    let down = root.join("Descargas");

    // Settings survive a round trip.
    let file = root.join("ajustes.toml");
    let mut set = Settings {
        ventana: Some([-1200, 40, 1300, 800]),
        de_paso: vec![videos.join("guion.txt")],
        ..Default::default()
    };
    set.aspecto.insert(
        settings::key(&videos),
        settings::Look {
            color: Some(3),
            simbolo: Some("star".into()),
        },
    );
    set.save_to(&file)?;
    ensure(
        Settings::load_from(&file) == set,
        "Los ajustes no vuelven igual",
    )?;

    // Real file operations, without dialogs.
    let guion = videos.join("guion.txt");
    ops::run(None, &Op::Copy(vec![guion.clone()], down.clone()), true)?;
    ensure(
        guion.exists() && down.join("guion.txt").exists(),
        "Copiar falló",
    )?;
    let voz = videos.join("voz_final.wav");
    ops::run(None, &Op::Move(vec![voz.clone()], down.clone()), true)?;
    ensure(
        !voz.exists() && down.join("voz_final.wav").exists(),
        "Mover falló",
    )?;
    ops::run(
        None,
        &Op::Rename(guion.clone(), "guión nuevo.txt".into()),
        true,
    )?;
    let guion = videos.join("guión nuevo.txt");
    ensure(guion.exists(), "Renombrar falló")?;
    let zip = videos.join("proyecto.zip");
    ops::run(None, &Op::Trash(vec![zip.clone()]), true)?;
    ensure(!zip.exists(), "La papelera falló")?;
    let nueva = ops::new_folder(&videos)?;
    ensure(nueva.is_dir(), "La carpeta nueva falló")?;
    ensure(
        ops::new_folder(&videos)? != nueva,
        "Dos carpetas nuevas con el mismo nombre",
    )?;

    // The app itself, with keys and clicks.
    let mut s = Stage::new((1360.0, 850.0), 1.0)?;
    let hwnd = s.app.hwnd;
    s.app.go(0, videos.clone(), false);
    s.settle()?;
    ensure(
        s.app.sort() == (Sort::Name, false),
        "El orden inicial no es por nombre",
    )?;
    let names: Vec<_> = s.app.panes[0]
        .shown
        .iter()
        .map(|e| e.name.clone())
        .collect();
    let at = |n: &str| names.iter().position(|x| x == n);
    ensure(
        at("miniatura_2.png") < at("miniatura_10.png") && at("miniatura_2.png").is_some(),
        "El orden natural falló",
    )?;

    // By date: newest first, in sections, and the other way round with a second click.
    age(
        &videos.join("poster_final.png"),
        Duration::from_secs(400 * 86_400),
    )?;
    age(&videos.join("Puñalada"), Duration::from_secs(800 * 86_400))?;
    s.app.go(0, videos.clone(), false);
    s.settle()?;
    s.click(&Act::SortBy(Sort::Date))?;
    s.settle()?;
    let ends = |s: &Stage| {
        let p = &s.app.panes[0];
        let name = |e: Option<&crate::model::Entry>| e.map(|e| e.name.clone()).unwrap_or_default();
        (name(p.shown.first()), name(p.shown.last()))
    };
    let p = &s.app.panes[0];
    ensure(
        ends(&s).1 == "Puñalada"
            && p.sections.len() == 3
            && p.sections[0].1 == "Hoy"
            && s.app.set.orden == "fecha",
        &format!("Ordenar por fecha falló: {:?}", p.sections),
    )?;
    s.click(&Act::SortBy(Sort::Date))?;
    s.settle()?;
    ensure(
        ends(&s).0 == "Puñalada",
        "Al revés no empieza por lo más antiguo",
    )?;
    s.click(&Act::SortBy(Sort::Name))?;
    s.settle()?;
    s.app.toast = None;

    // Space on a picture, and copying it.
    s.pick("miniatura_2.png")?;
    s.key(VK_SPACE);
    s.settle()?;
    ensure(
        matches!(
            s.app.quick.as_ref().map(|q| &q.shown),
            Some(Shown::Image(Some(_), 600, 1000))
        ),
        "La vista rápida de la imagen falló",
    )?;
    shell::copy_text(hwnd, "antes");
    s.click(&Act::QuickCopy)?;
    let end = Instant::now() + Duration::from_secs(10);
    while s.app.toast.is_none() && Instant::now() < end {
        pump();
        s.app.receive();
    }
    let (w, h, px) = clipboard_image()?;
    ensure(
        (w, h) == (600, 1000),
        "La imagen copiada no tiene su tamaño",
    )?;
    let want = picture(600, 1000, 3);
    ensure(
        px == want.data[..4],
        "La imagen copiada no tiene sus colores",
    )?;

    // With the view open, arrows change file and Space closes it.
    let before = s.app.quick.as_ref().map(|q| q.entry.name.clone());
    s.key(VK_RIGHT);
    ensure(
        s.app.quick.as_ref().map(|q| q.entry.name.clone()) != before,
        "Las flechas no cambian de archivo en la vista rápida",
    )?;
    s.key(VK_SPACE);
    ensure(
        s.app.quick.is_none(),
        "El espacio no cierra la vista rápida",
    )?;

    // Space on a text: a piece of it, and all of it.
    s.pick("guión nuevo.txt")?;
    s.key(VK_SPACE);
    s.settle()?;
    let (r, _) = s
        .app
        .hits
        .iter()
        .rev()
        .find(|h| h.1 == Act::QuickText)
        .cloned()
        .ok_or("El texto no se ve")?;
    // Drag across the first line.
    s.app.mouse_down(r.left + 13.0, r.top + 20.0);
    s.app.mouse_move(r.right - 20.0, r.top + 20.0);
    s.app.mouse_up();
    s.ctrl(VK_C);
    let t = shell::paste_text(hwnd).unwrap_or_default();
    ensure(
        t.trim() == "Guion de prueba",
        &format!("Copiar selección dio «{t}»"),
    )?;
    s.app.double_click(r.left + 20.0, r.top + 20.0);
    s.ctrl(VK_C);
    let t = shell::paste_text(hwnd).unwrap_or_default();
    ensure(t == "Guion", &format!("El doble clic eligió «{t}»"))?;
    s.ctrl(VK_A);
    s.ctrl(VK_C);
    let t = shell::paste_text(hwnd)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    ensure(
        t == SCRIPT.replace("\r\n", "\n"),
        "Copiar todo el texto falló",
    )?;
    s.key(VK_ESCAPE);

    // Copy and paste files between folders.
    s.pick("fondo_escena.png")?;
    s.ctrl(VK_C);
    s.app.go(0, down.clone(), true);
    s.settle()?;
    s.ctrl(VK_V);
    s.settle()?;
    ensure(
        down.join("fondo_escena.png").exists(),
        "Pegar un archivo falló",
    )?;
    s.key(VK_BACK);
    ensure(s.app.panes[0].path == root, "Subir de carpeta falló")?;
    s.settle()?;
    s.app.press_key(VK_LEFT, false, false, true);
    ensure(s.app.panes[0].path == down, "Volver atrás falló")?;
    s.settle()?;

    // The shelf carries a file and forgets it once moved.
    s.pick("efecto_puerta.wav")?;
    s.ctrl(VK_D);
    s.app.go(0, videos.clone(), true);
    s.settle()?;
    s.click(&Act::ShelfMove)?;
    s.settle()?;
    ensure(
        videos.join("efecto_puerta.wav").exists(),
        "Mover aquí falló",
    )?;
    ensure(
        !down.join("efecto_puerta.wav").exists(),
        "Mover aquí dejó una copia",
    )?;
    ensure(s.app.set.de_paso.is_empty(), "El estante no se vació")?;

    // Rename from the keyboard; a bad name changes nothing.
    s.settle()?;
    s.pick("poster_final.png")?;
    s.key(VK_F2);
    for c in "cartel".chars() {
        s.app.typed(c);
    }
    s.key(VK_RETURN);
    s.settle()?;
    ensure(videos.join("cartel.png").exists(), "Renombrar con F2 falló")?;
    // Dropping a folder into itself is refused.
    let d = videos.join("Miniaturas");
    ensure(
        crate::model::transferable(std::slice::from_ref(&d), &d, true).is_empty(),
        "Una carpeta cabe dentro de sí misma",
    )?;

    // The size slider: dragging it to the end, and Ctrl with minus.
    s.app.panel = Panel::Look;
    s.settle()?;
    s.click(&Act::IconSize)?;
    let half = s.app.set.iconos;
    ensure(
        half == 90,
        &format!("El centro del deslizador dio {half} %"),
    )?;
    let t = s.app.size_track;
    s.app.mouse_down(t.left + 5.0, t.top);
    s.app.mouse_move(t.right + 50.0, t.top);
    s.app.mouse_up();
    ensure(
        s.app.set.iconos == settings::ICONS.1,
        "El deslizador no llega al final",
    )?;
    s.key(VK_ESCAPE);
    s.ctrl(VK_SUBTRACT);
    ensure(
        s.app.set.iconos == settings::ICONS.1 - 10,
        "Ctrl y menos no achica",
    )?;

    // Search.
    s.ctrl(VK_F);
    for c in "tr".chars() {
        s.app.typed(c);
    }
    ensure(
        s.app.panes[0]
            .shown
            .iter()
            .any(|e| e.name.starts_with("Tráiler")),
        "Buscar falló",
    )?;
    ensure(
        worker::list(&videos, false)?.len() > s.app.panes[0].shown.len(),
        "Buscar no filtró",
    )?;
    test_zips(&mut s, root)?;
    test_deep(&mut s, root)?;
    test_undo(&mut s, root)?;
    test_tabs(&mut s, root)?;
    Ok(())
}

fn names(s: &Stage) -> Vec<String> {
    let p = &s.app.panes[s.app.active];
    p.shown.iter().map(|e| e.name.clone()).collect()
}

/// Looking in the folders inside: names and sizes.
fn test_deep(s: &mut Stage, root: &Path) -> Outcome {
    let dir = root.join("Hondo");
    let far = dir.join("Uno").join("Dos");
    std::fs::create_dir_all(&far)?;
    std::fs::create_dir_all(dir.join("Poco"))?;
    std::fs::write(far.join("clip lejano.txt"), vec![b'a'; 70_000])?;
    std::fs::write(dir.join("Uno").join("otro.txt"), vec![b'a'; 5_000])?;
    std::fs::write(dir.join("Poco").join("nada.txt"), "a")?;
    std::fs::write(dir.join("clip cercano.txt"), vec![b'a'; 9_000])?;
    s.app.go(0, dir.clone(), false);
    s.settle()?;
    s.ctrl(VK_F);
    s.write("CLIP");
    s.settle()?;
    ensure(
        names(s) == ["clip cercano.txt", "clip lejano.txt"] && s.app.panes[0].sections.len() == 2,
        &format!("Buscar en subcarpetas dio {:?}", names(s)),
    )?;
    let e = s.app.panes[0].shown[1].clone();
    ensure(
        s.app.place_of(0, &e).as_deref() == Some("Uno\\Dos"),
        "No dice dónde está lo encontrado",
    )?;
    s.choose("clip lejano.txt", "Ir a su carpeta")?;
    ensure(
        s.app.panes[0].path == far && s.app.selected().len() == 1,
        "«Ir a su carpeta» falló",
    )?;
    // In the whole computer, and stopping it.
    s.ctrl(VK_F);
    s.write("clip");
    s.settle()?;
    s.click(&Act::Everywhere(0, true))?;
    let going = |s: &Stage| {
        s.app.panes[0]
            .hunt
            .as_ref()
            .is_some_and(|h| h.leash.is_some())
    };
    ensure(going(s), "Buscar en todo el PC no empieza")?;
    s.click(&Act::ClearSearch)?;
    ensure(!going(s), "Borrar la búsqueda no la para")?;
    s.app.panes[0].everywhere = false;

    s.app.weigh(0, dir.clone());
    s.settle()?;
    let v: Vec<_> = s.app.panes[0].shown.iter().map(|e| e.size).collect();
    ensure(
        v == [75_000, 9_000, 1] && names(s)[0] == "Uno",
        &format!("Los tamaños salen mal: {v:?} {:?}", names(s)),
    )?;
    s.app.go(0, dir.join("Uno"), true);
    s.settle()?;
    ensure(
        s.app.panes[0].shown[0].size == 70_000,
        "Al entrar se pierden los tamaños",
    )?;
    s.key(VK_ESCAPE);
    ensure(s.app.panes[0].weigh.is_none(), "Esc no deja de medir")?;
    s.settle()?;
    Ok(())
}

/// Ctrl+Z after each kind of change, with real files.
fn test_undo(s: &mut Stage, root: &Path) -> Outcome {
    let dir = root.join("Deshacer");
    let to = dir.join("Destino");
    std::fs::create_dir_all(&to)?;
    let files = ["uno.txt", "dos.txt", "tres.txt"];
    for f in files {
        std::fs::write(dir.join(f), f)?;
    }
    // What each file holds is its first name, so nothing can be swapped unseen.
    let intact = |what: &str| -> Outcome {
        for f in files {
            let t = std::fs::read_to_string(dir.join(f)).unwrap_or_default();
            ensure(t == f, &format!("{what}: {f} no volvió"))?;
        }
        let n = std::fs::read_dir(&dir)?.count();
        ensure(n == 4, &format!("{what}: quedan {n} elementos, no 4"))
    };
    let undo = |s: &mut Stage, what: &str| -> Outcome {
        s.settle()?;
        s.ctrl(VK_Z);
        s.settle()?;
        let t = s.app.toast.clone().unwrap_or_default();
        ensure(!t.1, &format!("{what}: {}", t.0))?;
        intact(&format!("{what} («{}»)", t.0))
    };
    s.app.go(0, dir.clone(), false);
    s.settle()?;

    s.pick("uno.txt")?;
    s.key(VK_F2);
    s.write("otro");
    s.key(VK_RETURN);
    s.settle()?;
    ensure(dir.join("otro.txt").exists(), "No renombró")?;
    undo(s, "Deshacer un nombre")?;

    s.pick("dos.txt")?;
    s.key(VK_DELETE);
    s.settle()?;
    ensure(!dir.join("dos.txt").exists(), "No borró")?;
    undo(s, "Deshacer un borrado")?;

    s.pick("tres.txt")?;
    s.ctrl(VK_X);
    s.app.go(0, to.clone(), true);
    s.settle()?;
    s.ctrl(VK_V);
    s.settle()?;
    ensure(to.join("tres.txt").exists(), "No movió")?;
    undo(s, "Deshacer un movimiento")?;

    s.app.go(0, dir.clone(), true);
    s.settle()?;
    s.pick("tres.txt")?;
    s.ctrl(VK_C);
    s.app.go(0, to.clone(), true);
    s.settle()?;
    s.ctrl(VK_V);
    s.settle()?;
    ensure(to.join("tres.txt").exists(), "No copió")?;
    undo(s, "Deshacer una copia")?;
    ensure(!to.join("tres.txt").exists(), "La copia sigue ahí")?;

    // Several names at once, seen first and undone in one go.
    s.app.go(0, dir.clone(), true);
    s.settle()?;
    let v = s.app.panes[0].shown.iter().enumerate();
    s.app.panes[0].sel.items = v.filter(|e| !e.1.is_dir()).map(|e| e.0).collect();
    s.key(VK_F2);
    s.write("Clip");
    let new = s.app.many().map(|m| m.new.clone()).unwrap_or_default();
    ensure(
        new == ["Clip 1.txt", "Clip 2.txt", "Clip 3.txt"],
        &format!("Los nombres nuevos salen mal: {new:?}"),
    )?;
    s.settle()?;
    s.click(&Act::ManyApply)?;
    s.settle()?;
    ensure(
        new.iter().all(|n| dir.join(n).exists()) && !dir.join("uno.txt").exists(),
        "No cambió los nombres",
    )?;
    undo(s, "Deshacer varios nombres")?;

    // Names that go round, and the way back.
    let ring = [
        ("uno.txt", "dos.txt"),
        ("dos.txt", "tres.txt"),
        ("tres.txt", "uno.txt"),
    ];
    let ring = ring.map(|(a, b)| (dir.join(a), b.to_string())).to_vec();
    let (r, back) = ops::run_noted(None, &Op::RenameMany(ring), true);
    r?;
    let t = std::fs::read_to_string(dir.join("dos.txt"))?;
    ensure(t == "uno.txt", "Los nombres cruzados fallan")?;
    let back = back.ok_or("Los nombres cruzados no se pueden deshacer")?;
    ops::run_noted(None, &Op::Undo(back), true).0?;
    intact("Deshacer nombres cruzados")?;

    // If the file is not there any more, it says so.
    s.settle()?;
    s.pick("uno.txt")?;
    s.key(VK_F2);
    s.write("perdido");
    s.key(VK_RETURN);
    s.settle()?;
    std::fs::rename(dir.join("perdido.txt"), root.join("lejos.txt"))?;
    s.ctrl(VK_Z);
    ensure(
        s.app.toast.as_ref().is_some_and(|t| t.1),
        "No avisa de que ya no se puede deshacer",
    )?;
    s.settle()?;
    Ok(())
}

fn test_tabs(s: &mut Stage, root: &Path) -> Outcome {
    let (a, b) = (root.join("Hondo"), root.join("Deshacer"));
    s.app.go(0, a.clone(), false);
    s.settle()?;
    s.ctrl(VK_T);
    s.app.go(0, b.clone(), true);
    s.settle()?;
    let here = |s: &Stage| s.app.panes[0].path.clone();
    s.ctrl(VK_TAB);
    ensure(here(s) == a, "Ctrl+Tab no cambia de pestaña")?;
    s.settle()?;
    s.click(&Act::Tab(0, 1))?;
    ensure(here(s) == b, "El clic no cambia de pestaña")?;
    s.app.press_key(VK_LEFT, false, false, true);
    ensure(here(s) == a, "La pestaña no recuerda por dónde pasó")?;
    s.app.press_key(VK_RIGHT, false, false, true);
    s.app.open_outside(a.clone());
    ensure(
        here(s) == a && s.app.panes[0].tabs.len() == 2,
        "Una carpeta ya abierta se repite",
    )?;
    s.app.remember_tabs();
    ensure(
        s.app.set.pestanas == [a.clone(), b.clone()] && s.app.set.pestana == 0,
        "No recuerda las pestañas",
    )?;
    s.ctrl(VK_W);
    ensure(
        here(s) == b && s.app.panes[0].tabs.len() == 1,
        "Ctrl+W no cierra la pestaña",
    )?;
    s.settle()?;
    // A drive that goes away takes its folders with it.
    s.app.new_tab(0, a, false);
    s.app.leave_drive(root);
    let left = s.app.panes[0].tab_paths();
    ensure(
        !left.iter().any(|p| crate::model::is_inside(p, root)),
        &format!("Quedan carpetas de la unidad: {left:?}"),
    )?;
    s.settle()?;
    Ok(())
}

/// Size and first pixel (top left) of the picture in the clipboard.
fn clipboard_image() -> std::result::Result<(i32, i32, [u8; 4]), Box<dyn std::error::Error>> {
    use windows::Win32::Graphics::Gdi::BITMAPV5HEADER;
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::*;
    use windows::Win32::System::Ole::CF_DIBV5;
    unsafe {
        OpenClipboard(None)?;
        let read = || -> Result<(i32, i32, [u8; 4])> {
            let g = HGLOBAL(GetClipboardData(CF_DIBV5.0 as u32)?.0);
            let p = GlobalLock(g) as *const u8;
            let h = &*(p as *const BITMAPV5HEADER);
            let (w, hh) = (h.bV5Width, h.bV5Height);
            // Positive heights are stored from the bottom up.
            let row = if hh > 0 { hh as usize - 1 } else { 0 };
            let px = p.add(h.bV5Size as usize + row * w as usize * 4);
            let c = [*px, *px.add(1), *px.add(2), *px.add(3)];
            let _ = GlobalUnlock(g);
            Ok((w, hh.abs(), c))
        };
        let r = read();
        CloseClipboard()?;
        Ok(r?)
    }
}
