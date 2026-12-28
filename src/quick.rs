//! Small helpers for the drawer's search: sums, Windows settings and Spanish names for
//! Windows' own apps. Pure logic, tested on Linux.

/// Evaluates a sum typed in the search ("12*8", "=3,5/2", "(2+3)^2", "15% de 80" is not
/// supported). Returns `None` when the text is not a sum.
pub fn calc(input: &str) -> Option<f64> {
    let explicit = input.trim_start().starts_with('=');
    let s: String = input
        .trim()
        .trim_start_matches('=')
        .chars()
        .map(|c| match c {
            ',' => '.',
            'x' | 'X' | '×' => '*',
            '÷' => '/',
            c => c,
        })
        .filter(|c| !c.is_whitespace())
        .collect();
    if s.is_empty()
        || !s
            .chars()
            .all(|c| c.is_ascii_digit() || "+-*/^%().".contains(c))
        || !s.chars().any(|c| c.is_ascii_digit())
    {
        return None;
    }
    // Without "=", a bare number is not a sum.
    if !explicit && !s.chars().skip(1).any(|c| "+-*/^%".contains(c)) {
        return None;
    }
    let mut p = Parser {
        s: s.as_bytes(),
        i: 0,
    };
    let v = p.expr()?;
    (p.i == p.s.len() && v.is_finite()).then_some(v)
}

/// "3.5" -> "3,5", at most 6 decimals, no trailing zeros.
pub fn format_number(v: f64) -> String {
    let r = (v * 1e6).round() / 1e6;
    let mut s = format!("{r:.6}");
    while s.contains('.') && (s.ends_with('0') || s.ends_with('.')) {
        s.pop();
    }
    if s == "-0" {
        s = "0".into();
    }
    s.replace('.', ",")
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn expr(&mut self) -> Option<f64> {
        let mut v = self.term()?;
        while let Some(c @ (b'+' | b'-')) = self.peek() {
            self.i += 1;
            let r = self.term()?;
            v = if c == b'+' { v + r } else { v - r };
        }
        Some(v)
    }

    fn term(&mut self) -> Option<f64> {
        let mut v = self.power()?;
        while let Some(c @ (b'*' | b'/' | b'%')) = self.peek() {
            self.i += 1;
            let r = self.power()?;
            v = match c {
                b'*' => v * r,
                b'/' => v / r,
                _ => v % r,
            };
        }
        Some(v)
    }

    fn power(&mut self) -> Option<f64> {
        let base = self.unary()?;
        if self.peek() == Some(b'^') {
            self.i += 1;
            let exp = self.power()?;
            return Some(base.powf(exp));
        }
        Some(base)
    }

    fn unary(&mut self) -> Option<f64> {
        match self.peek()? {
            b'-' => {
                self.i += 1;
                Some(-self.unary()?)
            }
            b'+' => {
                self.i += 1;
                self.unary()
            }
            b'(' => {
                self.i += 1;
                let v = self.expr()?;
                (self.peek() == Some(b')')).then(|| {
                    self.i += 1;
                    v
                })
            }
            _ => {
                let start = self.i;
                while self.peek().is_some_and(|c| c.is_ascii_digit() || c == b'.') {
                    self.i += 1;
                }
                std::str::from_utf8(&self.s[start..self.i])
                    .ok()?
                    .parse()
                    .ok()
            }
        }
    }
}

/// Windows settings pages the search can open: name, extra words, URI.
pub const SETTINGS: [(&str, &str, &str); 30] = [
    (
        "Volumen y sonido",
        "audio altavoz micro micrófono",
        "ms-settings:sound",
    ),
    (
        "Pantalla y escala",
        "monitor resolución brillo hdr",
        "ms-settings:display",
    ),
    (
        "Wi-Fi",
        "wifi red inalámbrica internet",
        "ms-settings:network-wifi",
    ),
    (
        "Red e Internet",
        "ethernet cable conexión",
        "ms-settings:network",
    ),
    (
        "Bluetooth y dispositivos",
        "auriculares mando",
        "ms-settings:bluetooth",
    ),
    (
        "Fondo de escritorio",
        "fondo pantalla wallpaper",
        "ms-settings:personalization-background",
    ),
    (
        "Colores y modo oscuro",
        "tema claro oscuro acento",
        "ms-settings:colors",
    ),
    (
        "Notificaciones",
        "avisos alertas",
        "ms-settings:notifications",
    ),
    (
        "No molestar",
        "concentración focus",
        "ms-settings:quiethours",
    ),
    (
        "Energía y batería",
        "suspender apagar pantalla",
        "ms-settings:powersleep",
    ),
    (
        "Almacenamiento",
        "disco espacio limpiar",
        "ms-settings:storagesense",
    ),
    (
        "Aplicaciones instaladas",
        "desinstalar programas apps",
        "ms-settings:appsfeatures",
    ),
    (
        "Aplicaciones de inicio",
        "arranque startup",
        "ms-settings:startupapps",
    ),
    (
        "Aplicaciones predeterminadas",
        "abrir con navegador",
        "ms-settings:defaultapps",
    ),
    (
        "Windows Update",
        "actualizar actualizaciones",
        "ms-settings:windowsupdate",
    ),
    (
        "Mouse",
        "ratón cursor velocidad",
        "ms-settings:mousetouchpad",
    ),
    (
        "Teclado e idioma",
        "idioma escribir distribución",
        "ms-settings:regionlanguage",
    ),
    (
        "Fecha y hora",
        "reloj zona horaria",
        "ms-settings:dateandtime",
    ),
    ("Impresoras", "imprimir escáner", "ms-settings:printers"),
    (
        "Juegos y Game Bar",
        "game mode modo juego xbox",
        "ms-settings:gaming-gamebar",
    ),
    (
        "Gráficos",
        "gpu tarjeta gráfica rendimiento",
        "ms-settings:display-advancedgraphics",
    ),
    (
        "Privacidad y seguridad",
        "permisos cámara micrófono",
        "ms-settings:privacy",
    ),
    (
        "Seguridad de Windows",
        "antivirus defender firewall",
        "windowsdefender:",
    ),
    (
        "Cuentas",
        "usuario contraseña inicio de sesión",
        "ms-settings:accounts",
    ),
    (
        "Proyectar y varias pantallas",
        "duplicar extender monitores",
        "ms-settings:project",
    ),
    (
        "Portapapeles",
        "copiar pegar historial",
        "ms-settings:clipboard",
    ),
    (
        "Capturas y grabación",
        "captura pantalla recortes",
        "ms-settings:gaming-gamedvr",
    ),
    (
        "Accesibilidad",
        "lupa contraste narrador",
        "ms-settings:easeofaccess",
    ),
    ("Configuración", "ajustes windows", "ms-settings:"),
    ("Panel de control", "control clásico", "control.exe"),
];

fn fold(s: &str) -> String {
    crate::search::normalize(s)
}

/// Settings pages matching the query (name first, then extra words).
pub fn settings_matching(query: &str, max: usize) -> Vec<usize> {
    let q = fold(query.trim());
    if q.chars().count() < 3 {
        return Vec::new();
    }
    let mut by_name: Vec<usize> = Vec::new();
    let mut by_words: Vec<usize> = Vec::new();
    for (i, (name, words, _)) in SETTINGS.iter().enumerate() {
        if fold(name).split(' ').any(|w| w.starts_with(&q)) || fold(name).starts_with(&q) {
            by_name.push(i);
        } else if fold(words).split(' ').any(|w| w.starts_with(&q)) {
            by_words.push(i);
        }
    }
    by_name.extend(by_words);
    by_name.truncate(max);
    by_name
}

/// Spanish names for Windows' own apps when Windows shows them in English.
pub fn spanish_name(name: &str) -> Option<&'static str> {
    Some(match name {
        "File Explorer" => "Explorador de archivos",
        "Task Manager" => "Administrador de tareas",
        "Settings" => "Configuración",
        "Calculator" => "Calculadora",
        "Notepad" => "Bloc de notas",
        "Snipping Tool" => "Recortes",
        "Photos" => "Fotos",
        "Camera" => "Cámara",
        "Clock" => "Reloj",
        "Control Panel" => "Panel de control",
        "Command Prompt" => "Símbolo del sistema",
        "Media Player" => "Reproductor multimedia",
        "Sound Recorder" => "Grabadora de sonido",
        "Calendar" => "Calendario",
        "Mail" => "Correo",
        "Weather" => "El tiempo",
        "Maps" => "Mapas",
        "Microsoft Store" => "Tienda de Microsoft",
        "Get Help" => "Obtener ayuda",
        "Tips" => "Consejos",
        "Feedback Hub" => "Centro de opiniones",
        "Phone Link" => "Enlace móvil",
        "Registry Editor" => "Editor del Registro",
        "Device Manager" => "Administrador de dispositivos",
        "Disk Cleanup" => "Liberador de espacio en disco",
        "Remote Desktop Connection" => "Conexión a Escritorio remoto",
        "Character Map" => "Mapa de caracteres",
        "On-Screen Keyboard" => "Teclado en pantalla",
        "Magnifier" => "Lupa",
        "Windows Security" => "Seguridad de Windows",
        "Xbox" => "Xbox",
        "Recycle Bin" => "Papelera de reciclaje",
        _ => return None,
    })
}

/// Splits a name into at most two lines of about `width` characters, breaking at spaces;
/// the second line ends in "…" if the rest does not fit.
pub fn two_lines(name: &str, width: usize) -> (String, String) {
    let words: Vec<&str> = name.split_whitespace().collect();
    let mut first = String::new();
    let mut i = 0;
    while i < words.len() {
        let add = if first.is_empty() {
            words[i].chars().count()
        } else {
            first.chars().count() + 1 + words[i].chars().count()
        };
        if add > width && !first.is_empty() {
            break;
        }
        if !first.is_empty() {
            first.push(' ');
        }
        first.push_str(words[i]);
        i += 1;
        if first.chars().count() >= width {
            break;
        }
    }
    let fit = |s: &str| -> String {
        if s.chars().count() <= width {
            s.to_string()
        } else {
            let mut t: String = s.chars().take(width.saturating_sub(1)).collect();
            t.push('…');
            t
        }
    };
    let rest = words[i..].join(" ");
    (fit(&first), fit(&rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums() {
        assert_eq!(calc("12*8"), Some(96.0));
        assert_eq!(calc("=3,5/2"), Some(1.75));
        assert_eq!(calc("(2+3)^2"), Some(25.0));
        assert_eq!(calc("2^3^2"), Some(512.0));
        assert_eq!(calc("-4 + 10"), Some(6.0));
        assert_eq!(calc("12x8"), Some(96.0));
        assert_eq!(calc("=42"), Some(42.0));
        assert_eq!(calc("42"), None);
        assert_eq!(calc("obs"), None);
        assert_eq!(calc("1/0"), None);
        assert_eq!(calc("2+"), None);
        assert_eq!(format_number(1.75), "1,75");
        assert_eq!(format_number(96.0), "96");
        assert_eq!(format_number(1.0 / 3.0), "0,333333");
    }

    #[test]
    fn settings_search() {
        let hits = settings_matching("volu", 4);
        assert_eq!(SETTINGS[hits[0]].0, "Volumen y sonido");
        let hits = settings_matching("micro", 4);
        assert!(hits.iter().any(|&i| SETTINGS[i].0 == "Volumen y sonido"));
        assert!(settings_matching("zz", 4).is_empty());
    }

    #[test]
    fn names_in_two_lines() {
        assert_eq!(
            two_lines("Explorador de archivos", 14),
            ("Explorador de".into(), "archivos".into())
        );
        assert_eq!(
            two_lines("OBS Studio", 14),
            ("OBS Studio".into(), "".into())
        );
        let (a, b) = two_lines("Administrador de tareas de Windows avanzado", 14);
        assert_eq!(a, "Administrador");
        assert!(b.ends_with('…') && b.chars().count() == 14);
        assert_eq!(
            spanish_name("File Explorer"),
            Some("Explorador de archivos")
        );
    }
}
