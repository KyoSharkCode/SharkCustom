//! Calendar events kept on this PC (`eventos.toml`), reminders and the answers of the
//! calendar's AI bar. Pure logic, tested on Linux.

use serde::{Deserialize, Serialize};

/// Minutes before the start at which an event with a reminder is announced.
pub const REMIND_BEFORE: i64 = 10;

/// Colors offered for events (sober, readable on dark and light): name and RGB.
pub const COLORS: [(&str, (u8, u8, u8)); 4] = [
    ("Morado", (0x9B, 0x8C, 0xFF)),
    ("Celeste", (0x7C, 0xC6, 0xFE)),
    ("Verde", (0x7F, 0xD8, 0xA6)),
    ("Naranja", (0xFF, 0xB8, 0x6B)),
];

pub type Date = (i32, u32, u32);

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub id: u32,
    pub title: String,
    pub date: Date,
    /// Minutes since midnight.
    pub start: u32,
    pub end: u32,
    pub color: usize,
    pub remind: bool,
}

impl Event {
    /// Absolute start, in minutes since 1970-01-01 (local time).
    pub fn start_abs(&self) -> i64 {
        days_from_civil(self.date) * 1440 + self.start as i64
    }

    pub fn time_range(&self) -> String {
        format!("{} – {}", time_12(self.start), time_12(self.end))
    }
}

/// How an event looks in `eventos.toml` (Spanish keys, readable by hand).
#[derive(Serialize, Deserialize)]
struct Stored {
    id: u32,
    titulo: String,
    fecha: String,
    inicio: String,
    fin: String,
    #[serde(default)]
    color: usize,
    #[serde(default = "yes")]
    avisar: bool,
}

fn yes() -> bool {
    true
}

#[derive(Serialize, Deserialize, Default)]
struct File {
    #[serde(default)]
    evento: Vec<Stored>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Events {
    pub list: Vec<Event>,
}

pub fn parse_date(s: &str) -> Option<Date> {
    let mut it = s.trim().split('-');
    let y = it.next()?.parse().ok()?;
    let m: u32 = it.next()?.parse().ok()?;
    let d: u32 = it.next()?.parse().ok()?;
    if it.next().is_some() || !(1..=12).contains(&m) {
        return None;
    }
    (d >= 1 && d <= crate::calendar::days_in_month(y, m)).then_some((y, m, d))
}

pub fn format_date(d: Date) -> String {
    format!("{:04}-{:02}-{:02}", d.0, d.1, d.2)
}

/// "18:30" -> 1110. "24:00" is allowed as the end of the day.
pub fn parse_time(s: &str) -> Option<u32> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    let t = h * 60 + m;
    (m < 60 && t <= 24 * 60).then_some(t)
}

pub fn format_time(t: u32) -> String {
    format!("{:02}:{:02}", t / 60, t % 60)
}

/// "6:00 p. m.", the 12-hour clock Kyo reads best.
pub fn time_12(t: u32) -> String {
    let t = t % (24 * 60);
    let (h, m) = (t / 60, t % 60);
    let hh = if h % 12 == 0 { 12 } else { h % 12 };
    let half = if h < 12 { "a. m." } else { "p. m." };
    format!("{hh}:{m:02} {half}")
}

/// Days since 1970-01-01 (Howard Hinnant's algorithm).
pub fn days_from_civil(d: Date) -> i64 {
    let (y, m, day) = (d.0 as i64, d.1 as i64, d.2 as i64);
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
pub fn civil_from_days(z: i64) -> Date {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    (y as i32, m, d)
}

#[cfg(test)]
pub fn add_days(d: Date, n: i64) -> Date {
    civil_from_days(days_from_civil(d) + n)
}

pub const WEEKDAYS: [&str; 7] = [
    "lunes",
    "martes",
    "miércoles",
    "jueves",
    "viernes",
    "sábado",
    "domingo",
];

/// "lunes 28 de diciembre de 2026".
pub fn long_date(d: Date) -> String {
    let wd = WEEKDAYS[crate::calendar::weekday(d.0, d.1, d.2) as usize % 7];
    let month = crate::calendar::MONTHS[(d.1 as usize).saturating_sub(1) % 12].to_lowercase();
    format!("{wd} {} de {month} de {}", d.2, d.0)
}

impl Events {
    pub fn from_toml(text: &str) -> Events {
        let file: File = toml::from_str(text).unwrap_or_default();
        let mut list: Vec<Event> = file
            .evento
            .into_iter()
            .filter_map(|s| {
                let start = parse_time(&s.inicio)?;
                let end = parse_time(&s.fin).unwrap_or(start + 60).max(start);
                Some(Event {
                    id: s.id,
                    title: s.titulo,
                    date: parse_date(&s.fecha)?,
                    start,
                    end,
                    color: s.color % COLORS.len(),
                    remind: s.avisar,
                })
            })
            .collect();
        // Ids must be unique: renumber repeated ones.
        let mut seen = std::collections::HashSet::new();
        let mut top = list.iter().map(|e| e.id).max().unwrap_or(0);
        for e in &mut list {
            if e.id == 0 || !seen.insert(e.id) {
                top += 1;
                e.id = top;
                seen.insert(top);
            }
        }
        Events { list }
    }

    pub fn to_toml(&self) -> String {
        let mut list: Vec<&Event> = self.list.iter().collect();
        list.sort_by_key(|e| (e.start_abs(), e.id));
        let file = File {
            evento: list
                .into_iter()
                .map(|e| Stored {
                    id: e.id,
                    titulo: e.title.clone(),
                    fecha: format_date(e.date),
                    inicio: format_time(e.start),
                    fin: format_time(e.end),
                    color: e.color,
                    avisar: e.remind,
                })
                .collect(),
        };
        let body = toml::to_string(&file).unwrap_or_default();
        format!(
            "# Eventos del calendario de SharkCustom. Se guardan solo en este PC.\n\
             # Horas en formato 24 h (18:00 = 6:00 p. m.). color: 0 morado, 1 celeste,\n\
             # 2 verde, 3 naranja. avisar: aviso en la isla 10 minutos antes.\n\n{body}"
        )
    }

    pub fn get(&self, id: u32) -> Option<&Event> {
        self.list.iter().find(|e| e.id == id)
    }

    /// Events of one day, by start time.
    pub fn on_day(&self, d: Date) -> Vec<&Event> {
        let mut v: Vec<&Event> = self.list.iter().filter(|e| e.date == d).collect();
        v.sort_by_key(|e| (e.start, e.id));
        v
    }

    /// Bit `n` set when day `n` of the month has an event.
    pub fn days_in_month(&self, year: i32, month: u32) -> u64 {
        self.list
            .iter()
            .filter(|e| e.date.0 == year && e.date.1 == month)
            .fold(0, |acc, e| acc | (1u64 << e.date.2))
    }

    /// Adds the event (id 0) or replaces the one with its id. Returns its id.
    pub fn upsert(&mut self, mut e: Event) -> u32 {
        if e.end < e.start {
            e.end = e.start;
        }
        if let Some(old) = self.list.iter_mut().find(|x| x.id == e.id && e.id != 0) {
            *old = e;
            return old.id;
        }
        e.id = self.list.iter().map(|x| x.id).max().unwrap_or(0) + 1;
        let id = e.id;
        self.list.push(e);
        id
    }

    pub fn remove(&mut self, id: u32) -> bool {
        let n = self.list.len();
        self.list.retain(|e| e.id != id);
        self.list.len() != n
    }

    /// Events whose reminder time falls in `(from, to]` (absolute minutes) and that
    /// have not started yet at `to`.
    pub fn due(&self, from: i64, to: i64) -> Vec<&Event> {
        let mut v: Vec<&Event> = self
            .list
            .iter()
            .filter(|e| {
                let at = e.start_abs() - REMIND_BEFORE;
                e.remind && at > from && at <= to && e.start_abs() >= to
            })
            .collect();
        v.sort_by_key(|e| e.start_abs());
        v
    }

    /// The next event that has not ended, within the next `days` days.
    pub fn next(&self, now: i64, days: i64) -> Option<&Event> {
        self.list
            .iter()
            .filter(|e| {
                let end = days_from_civil(e.date) * 1440 + e.end as i64;
                end > now && e.start_abs() < now + days * 1440
            })
            .min_by_key(|e| (e.start_abs(), e.id))
    }

    /// The events the AI bar gets to see: a week back to two months ahead.
    pub fn context_for_ai(&self, today: Date) -> String {
        let (a, b) = (days_from_civil(today) - 7, days_from_civil(today) + 62);
        let mut v: Vec<&Event> = self
            .list
            .iter()
            .filter(|e| (a..=b).contains(&days_from_civil(e.date)))
            .collect();
        v.sort_by_key(|e| e.start_abs());
        if v.is_empty() {
            return "(ninguno)".into();
        }
        v.iter()
            .take(80)
            .map(|e| {
                format!(
                    "id {} | {} ({}) | {}-{} | color {} | {}",
                    e.id,
                    format_date(e.date),
                    WEEKDAYS[crate::calendar::weekday(e.date.0, e.date.1, e.date.2) as usize % 7],
                    format_time(e.start),
                    format_time(e.end),
                    e.color,
                    e.title
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// "Stream de LoL a las 6:00 p. m." (today), "mañana a las…", "el viernes a las…",
/// for the drawer's greeting. Events already running say "ahora".
pub fn next_line(events: &Events, now: i64) -> Option<String> {
    let e = events.next(now, 7)?;
    let today = now.div_euclid(1440);
    let day = days_from_civil(e.date);
    let when = if e.start_abs() <= now {
        "ahora".to_string()
    } else {
        let at = format!("a las {}", time_12(e.start));
        match day - today {
            0 => at,
            1 => format!("mañana {at}"),
            _ => format!(
                "el {} {at}",
                WEEKDAYS[crate::calendar::weekday(e.date.0, e.date.1, e.date.2) as usize % 7]
            ),
        }
    };
    Some(format!("{} {when}", e.title))
}

/// Side-by-side lanes for overlapping events of one day (sorted by start): for each
/// event, its lane and how many lanes its cluster of overlapping events needs.
pub fn lanes(day: &[&Event]) -> Vec<(usize, usize)> {
    let mut out = vec![(0, 1); day.len()];
    let mut i = 0;
    while i < day.len() {
        // A cluster runs while events keep overlapping the ones before.
        let mut ends: Vec<u32> = Vec::new();
        let mut cluster_end = day[i].end.max(day[i].start + 1);
        let mut j = i;
        while j < day.len() && (j == i || day[j].start < cluster_end) {
            let e = day[j];
            let end = e.end.max(e.start + 1);
            let lane = match ends.iter().position(|&x| x <= e.start) {
                Some(l) => {
                    ends[l] = end;
                    l
                }
                None => {
                    ends.push(end);
                    ends.len() - 1
                }
            };
            out[j].0 = lane;
            cluster_end = cluster_end.max(end);
            j += 1;
        }
        for o in &mut out[i..j] {
            o.1 = ends.len();
        }
        i = j;
    }
    out
}

/// What the AI bar proposes; shown in the form before anything is saved.
#[derive(Clone, Debug, PartialEq)]
pub enum Proposal {
    Create(Event),
    Update(Event),
    Delete(u32),
    /// Nothing to do: Claude explains why (or asks for more detail).
    Nothing(String),
}

/// JSON schema of the AI bar's answer (structured output).
pub fn ai_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["accion", "id", "titulo", "fecha", "inicio", "fin", "color", "nota"],
        "properties": {
            "accion": { "type": "string", "enum": ["crear", "cambiar", "borrar", "nada"] },
            "id": { "type": "integer", "description": "Id del evento a cambiar o borrar; 0 al crear." },
            "titulo": { "type": "string" },
            "fecha": { "type": "string", "description": "AAAA-MM-DD" },
            "inicio": { "type": "string", "description": "HH:MM en 24 h" },
            "fin": { "type": "string", "description": "HH:MM en 24 h" },
            "color": { "type": "integer", "description": "0 morado, 1 celeste, 2 verde, 3 naranja" },
            "nota": { "type": "string", "description": "Una frase corta para la persona." }
        }
    })
}

pub const AI_SYSTEM: &str = "Eres el asistente del calendario de SharkCustom, en el PC de Kyo. \
Conviertes lo que escribe en una acción sobre su calendario: crear un evento, cambiar uno \
existente, borrar uno, o nada si no se entiende o falta información (entonces explica en \
«nota» qué falta). Usa la fecha y hora actuales que te doy para entender «mañana», «el \
viernes», «a las 5» (si no dice a. m. o p. m., elige la hora razonable: clases y citas de \
día, streams y ocio de tarde o noche). Si no da hora de fin, pon una hora después. Al cambiar \
o borrar, usa el id de la lista; conserva lo que no pida cambiar. Si no pide color, mantén el \
del evento o usa 0. Escribe el título corto y en español, como lo diría ella. La «nota» es una \
frase breve en español latinoamericano que resume lo que harás.";

pub fn ai_user_message(now: Date, minute: u32, events: &Events, request: &str) -> String {
    format!(
        "Ahora: {}, {}.\nEventos (id | fecha | hora | color | título):\n{}\n\nLo que escribió: {}",
        long_date(now),
        time_12(minute),
        events.context_for_ai(now),
        request.trim()
    )
}

/// Reads the AI bar's JSON answer. Unknown ids and bad dates become `Nothing`.
pub fn parse_ai(json: &str, events: &Events) -> Proposal {
    #[derive(Deserialize)]
    struct Reply {
        accion: String,
        #[serde(default)]
        id: i64,
        #[serde(default)]
        titulo: String,
        #[serde(default)]
        fecha: String,
        #[serde(default)]
        inicio: String,
        #[serde(default)]
        fin: String,
        #[serde(default)]
        color: i64,
        #[serde(default)]
        nota: String,
    }
    let Ok(r) = serde_json::from_str::<Reply>(json.trim()) else {
        return Proposal::Nothing("No entendí la respuesta de Claude. Prueba otra vez.".into());
    };
    let note = if r.nota.trim().is_empty() {
        "No sé qué hacer con eso. Prueba con fecha y hora.".to_string()
    } else {
        r.nota.trim().to_string()
    };
    let existing = u32::try_from(r.id).ok().and_then(|id| events.get(id));
    let build = |base: Option<&Event>| -> Option<Event> {
        let date = parse_date(&r.fecha).or(base.map(|b| b.date))?;
        let start = parse_time(&r.inicio).or(base.map(|b| b.start))?;
        let end = parse_time(&r.fin)
            .or(base.map(|b| b.end))
            .unwrap_or(start + 60)
            .max(start)
            .min(24 * 60);
        let title = if r.titulo.trim().is_empty() {
            base.map(|b| b.title.clone())?
        } else {
            r.titulo.trim().chars().take(80).collect()
        };
        Some(Event {
            id: base.map_or(0, |b| b.id),
            title,
            date,
            start,
            end,
            color: usize::try_from(r.color).unwrap_or(0) % COLORS.len(),
            remind: base.is_none_or(|b| b.remind),
        })
    };
    match r.accion.as_str() {
        "crear" => build(None).map_or(Proposal::Nothing(note), Proposal::Create),
        "cambiar" => match existing {
            Some(e) => build(Some(e)).map_or(Proposal::Nothing(note), Proposal::Update),
            None => Proposal::Nothing("No encontré ese evento en tu calendario.".into()),
        },
        "borrar" => match existing {
            Some(e) => Proposal::Delete(e.id),
            None => Proposal::Nothing("No encontré ese evento en tu calendario.".into()),
        },
        _ => Proposal::Nothing(note),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(id: u32, date: Date, start: u32, end: u32) -> Event {
        Event {
            id,
            title: format!("e{id}"),
            date,
            start,
            end,
            color: 0,
            remind: true,
        }
    }

    #[test]
    fn dates_round_trip() {
        for d in [(1970, 1, 1), (2026, 12, 28), (2024, 2, 29), (2000, 3, 1)] {
            assert_eq!(civil_from_days(days_from_civil(d)), d);
        }
        assert_eq!(days_from_civil((1970, 1, 1)), 0);
        assert_eq!(add_days((2026, 12, 31), 1), (2027, 1, 1));
        assert_eq!(parse_date("2026-02-30"), None);
        assert_eq!(parse_date("2026-12-28"), Some((2026, 12, 28)));
        assert_eq!(long_date((2026, 12, 28)), "lunes 28 de diciembre de 2026");
    }

    #[test]
    fn twelve_hour_clock() {
        assert_eq!(time_12(0), "12:00 a. m.");
        assert_eq!(time_12(12 * 60 + 5), "12:05 p. m.");
        assert_eq!(time_12(18 * 60), "6:00 p. m.");
        assert_eq!(parse_time("24:00"), Some(1440));
        assert_eq!(parse_time("7:61"), None);
    }

    #[test]
    fn file_round_trip() {
        let mut e = Events::default();
        let id = e.upsert(ev(0, (2026, 12, 28), 18 * 60, 21 * 60));
        e.upsert(ev(0, (2026, 12, 31), 19 * 60, 20 * 60));
        assert_eq!(id, 1);
        let back = Events::from_toml(&e.to_toml());
        assert_eq!(back.list.len(), 2);
        assert_eq!(back.get(1).unwrap().start, 18 * 60);
        assert_eq!(back.days_in_month(2026, 12), (1 << 28) | (1 << 31));
        assert!(Events::from_toml("basura = [").list.is_empty());
    }

    #[test]
    fn reminders_once_and_not_after_start() {
        let mut e = Events::default();
        e.upsert(ev(0, (2026, 12, 28), 18 * 60, 19 * 60));
        let start = days_from_civil((2026, 12, 28)) * 1440 + 18 * 60;
        assert!(e.due(start - 12, start - 11).is_empty());
        assert_eq!(e.due(start - 11, start - 10).len(), 1);
        assert!(e.due(start - 10, start - 9).is_empty());
        // Woke up from sleep after the start: no stale reminder.
        assert!(e.due(start - 60, start + 5).is_empty());
        assert_eq!(e.next(start - 30, 1).map(|x| x.id), Some(1));
        assert_eq!(e.next(start + 90, 1), None);
    }

    #[test]
    fn next_event_line() {
        let mut e = Events::default();
        e.upsert(ev(0, (2026, 12, 28), 18 * 60, 21 * 60));
        e.upsert(ev(0, (2027, 1, 1), 19 * 60, 20 * 60));
        let now = days_from_civil((2026, 12, 28)) * 1440 + 16 * 60;
        assert_eq!(next_line(&e, now).unwrap(), "e0 a las 6:00 p. m.");
        assert_eq!(next_line(&e, now + 150).unwrap(), "e0 ahora");
        assert_eq!(
            next_line(&e, now + 400).unwrap(),
            "e0 el viernes a las 7:00 p. m."
        );
    }

    #[test]
    fn overlapping_lanes() {
        let a = ev(1, (2026, 12, 28), 600, 720);
        let b = ev(2, (2026, 12, 28), 660, 780);
        let c = ev(3, (2026, 12, 28), 730, 800);
        let d = ev(4, (2026, 12, 28), 900, 960);
        assert_eq!(
            lanes(&[&a, &b, &c, &d]),
            vec![(0, 2), (1, 2), (0, 2), (0, 1)]
        );
    }

    #[test]
    fn ai_answers() {
        let mut e = Events::default();
        e.upsert(ev(0, (2026, 12, 31), 15 * 60, 16 * 60));
        let create = r#"{"accion":"crear","id":0,"titulo":"Stream","fecha":"2027-01-01","inicio":"20:00","fin":"23:00","color":3,"nota":"ok"}"#;
        match parse_ai(create, &e) {
            Proposal::Create(x) => {
                assert_eq!(
                    (x.date, x.start, x.end, x.color),
                    ((2027, 1, 1), 1200, 1380, 3)
                )
            }
            p => panic!("{p:?}"),
        }
        let change = r#"{"accion":"cambiar","id":1,"titulo":"","fecha":"","inicio":"17:00","fin":"18:00","color":0,"nota":"ok"}"#;
        match parse_ai(change, &e) {
            Proposal::Update(x) => assert_eq!((x.id, x.title.as_str(), x.start), (1, "e0", 1020)),
            p => panic!("{p:?}"),
        }
        let gone = r#"{"accion":"borrar","id":9,"titulo":"","fecha":"","inicio":"","fin":"","color":0,"nota":""}"#;
        assert!(matches!(parse_ai(gone, &e), Proposal::Nothing(_)));
        assert!(matches!(parse_ai("no json", &e), Proposal::Nothing(_)));
        assert!(
            ai_user_message((2026, 12, 28), 17 * 60, &e, " hola ").contains("id 1 | 2026-12-31")
        );
    }
}
