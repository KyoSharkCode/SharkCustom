//! Notification-area icons as apps announce them with `Shell_NotifyIcon` (pure logic).
//!
//! `Shell_NotifyIcon` sends the taskbar a `WM_COPYDATA` whose data is a signature,
//! the command and a `NOTIFYICONDATAW` with 32-bit handles. Older Windows versions
//! send a shorter structure: what is missing reads as zero.

pub const SIGNATURE: u32 = 0x3475_3423;
pub const NIM_ADD: u32 = 0;
pub const NIM_MODIFY: u32 = 1;
pub const NIM_DELETE: u32 = 2;
pub const NIM_SETVERSION: u32 = 4;
pub const NIF_MESSAGE: u32 = 0x01;
pub const NIF_ICON: u32 = 0x02;
pub const NIF_TIP: u32 = 0x04;
pub const NIF_STATE: u32 = 0x08;
pub const NIF_GUID: u32 = 0x20;
pub const NIS_HIDDEN: u32 = 0x01;

// Byte offsets inside the message.
const OFF_COMMAND: usize = 4;
const OFF_HWND: usize = 12;
const OFF_ID: usize = 16;
const OFF_FLAGS: usize = 20;
const OFF_CALLBACK: usize = 24;
const OFF_ICON: usize = 28;
const OFF_TIP: usize = 32;
const TIP_LEN: usize = 128;
const OFF_STATE: usize = 288;
const OFF_STATE_MASK: usize = 292;
const OFF_VERSION: usize = 808;
const OFF_GUID: usize = 944;

/// One `Shell_NotifyIcon` call.
#[derive(Debug, Clone, PartialEq)]
pub struct IconMsg {
    pub command: u32,
    pub hwnd: u32,
    pub id: u32,
    pub flags: u32,
    pub callback: u32,
    pub icon: u32,
    pub tip: String,
    pub state: u32,
    pub state_mask: u32,
    pub version: u32,
    pub guid: Option<[u8; 16]>,
}

fn u32_at(b: &[u8], off: usize) -> u32 {
    b.get(off..off + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .unwrap_or(0)
}

pub fn parse(b: &[u8]) -> Option<IconMsg> {
    if b.len() < OFF_ICON + 4 || u32_at(b, 0) != SIGNATURE {
        return None;
    }
    let flags = u32_at(b, OFF_FLAGS);
    let tip: Vec<u16> = (0..TIP_LEN)
        .map(|i| {
            let o = OFF_TIP + i * 2;
            b.get(o..o + 2)
                .map_or(0, |s| u16::from_le_bytes([s[0], s[1]]))
        })
        .take_while(|&c| c != 0)
        .collect();
    let guid = b
        .get(OFF_GUID..OFF_GUID + 16)
        .map(|s| {
            let mut g = [0u8; 16];
            g.copy_from_slice(s);
            g
        })
        .filter(|g| flags & NIF_GUID != 0 && g.iter().any(|&x| x != 0));
    Some(IconMsg {
        command: u32_at(b, OFF_COMMAND),
        hwnd: u32_at(b, OFF_HWND),
        id: u32_at(b, OFF_ID),
        flags,
        callback: u32_at(b, OFF_CALLBACK),
        icon: u32_at(b, OFF_ICON),
        tip: String::from_utf16_lossy(&tip),
        state: u32_at(b, OFF_STATE),
        state_mask: u32_at(b, OFF_STATE_MASK),
        version: u32_at(b, OFF_VERSION),
        guid,
    })
}

/// An icon we know about. `picture` and `exe` are filled in by the Windows side.
#[derive(Debug, Clone, Default)]
pub struct TrayIcon {
    pub hwnd: u32,
    pub id: u32,
    pub guid: Option<[u8; 16]>,
    pub callback: u32,
    pub version: u32,
    pub hidden: bool,
    pub tip: String,
    /// Our own copy of the icon handle (0 = none).
    pub picture: isize,
    /// Lower-case executable file name of the app.
    pub exe: String,
    /// Bumped whenever the picture changes, so drawing caches know.
    pub rev: u32,
}

impl TrayIcon {
    fn matches(&self, m: &IconMsg) -> bool {
        match (self.guid, m.guid) {
            (Some(a), Some(b)) => a == b,
            _ => self.hwnd == m.hwnd && self.id == m.id,
        }
    }

    /// Applies the fields the message carries; true if the picture changed.
    fn apply(&mut self, m: &IconMsg) -> bool {
        if m.flags & NIF_MESSAGE != 0 {
            self.callback = m.callback;
        }
        if m.flags & NIF_TIP != 0 {
            self.tip = m.tip.clone();
        }
        if m.flags & NIF_STATE != 0 && m.state_mask & NIS_HIDDEN != 0 {
            self.hidden = m.state & NIS_HIDDEN != 0;
        }
        if m.flags & NIF_ICON != 0 {
            self.rev = self.rev.wrapping_add(1);
            return true;
        }
        false
    }
}

/// What a message changed, for the Windows side to copy or free icon handles.
#[derive(Debug)]
pub enum Change {
    /// New icon at this index (its picture must be copied if the message has one).
    Added(usize),
    /// Existing icon at this index; `old_picture` must be freed and a new one copied.
    NewPicture { index: usize, old_picture: isize },
    /// Something else changed (tooltip, visibility...).
    Other,
    /// The icon was removed; its picture must be freed.
    Removed(TrayIcon),
    /// Nothing we track.
    Nothing,
}

#[derive(Default)]
pub struct Book {
    pub icons: Vec<TrayIcon>,
}

impl Book {
    pub fn apply(&mut self, m: &IconMsg) -> Change {
        let pos = self.icons.iter().position(|i| i.matches(m));
        match (m.command, pos) {
            (NIM_ADD, Some(i)) => {
                let old = self.icons.remove(i);
                self.push(m);
                Change::Removed(old).then_added(self.icons.len() - 1)
            }
            (NIM_ADD, None) => {
                self.push(m);
                Change::Added(self.icons.len() - 1)
            }
            // An icon added before we started: apps update theirs now and then.
            (NIM_MODIFY, None) if m.flags & NIF_MESSAGE != 0 && m.hwnd != 0 => {
                self.push(m);
                Change::Added(self.icons.len() - 1)
            }
            (NIM_MODIFY, Some(i)) => {
                let old_picture = self.icons[i].picture;
                if self.icons[i].apply(m) {
                    self.icons[i].picture = 0;
                    Change::NewPicture {
                        index: i,
                        old_picture,
                    }
                } else {
                    Change::Other
                }
            }
            (NIM_DELETE, Some(i)) => Change::Removed(self.icons.remove(i)),
            (NIM_SETVERSION, Some(i)) => {
                self.icons[i].version = m.version;
                Change::Nothing
            }
            _ => Change::Nothing,
        }
    }

    fn push(&mut self, m: &IconMsg) {
        let mut icon = TrayIcon {
            hwnd: m.hwnd,
            id: m.id,
            guid: m.guid,
            ..Default::default()
        };
        icon.apply(m);
        self.icons.push(icon);
    }
}

impl Change {
    /// A re-added icon: the old one goes away and the new one is set up. The old
    /// picture is freed by the caller through `Removed`, then the new one copied.
    fn then_added(self, index: usize) -> Change {
        match self {
            Change::Removed(old) => Change::NewPicture {
                index,
                old_picture: old.picture,
            },
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(command: u32, flags: u32, hwnd: u32, id: u32) -> Vec<u8> {
        let mut b = vec![0u8; 964];
        b[0..4].copy_from_slice(&SIGNATURE.to_le_bytes());
        b[4..8].copy_from_slice(&command.to_le_bytes());
        b[12..16].copy_from_slice(&hwnd.to_le_bytes());
        b[16..20].copy_from_slice(&id.to_le_bytes());
        b[20..24].copy_from_slice(&flags.to_le_bytes());
        b[24..28].copy_from_slice(&0x8001u32.to_le_bytes());
        b[28..32].copy_from_slice(&0x1234u32.to_le_bytes());
        for (i, c) in "Discord".encode_utf16().enumerate() {
            b[32 + i * 2..34 + i * 2].copy_from_slice(&c.to_le_bytes());
        }
        b
    }

    #[test]
    fn parses_full_and_short_messages() {
        let m = parse(&msg(NIM_ADD, NIF_MESSAGE | NIF_ICON | NIF_TIP, 7, 1)).unwrap();
        assert_eq!(
            (m.command, m.hwnd, m.id, m.callback, m.icon),
            (0, 7, 1, 0x8001, 0x1234)
        );
        assert_eq!(m.tip, "Discord");
        assert_eq!(m.guid, None);
        let short = parse(&msg(NIM_MODIFY, NIF_ICON, 7, 1)[..100]).unwrap();
        assert_eq!(short.version, 0);
        assert!(parse(&[0u8; 40]).is_none());
        assert!(parse(&[0u8; 3]).is_none());
    }

    #[test]
    fn icons_are_added_changed_hidden_and_removed() {
        let mut book = Book::default();
        let add = parse(&msg(NIM_ADD, NIF_MESSAGE | NIF_ICON, 7, 1)).unwrap();
        assert!(matches!(book.apply(&add), Change::Added(0)));
        book.icons[0].picture = 99;
        let change = parse(&msg(NIM_MODIFY, NIF_ICON, 7, 1)).unwrap();
        match book.apply(&change) {
            Change::NewPicture {
                index: 0,
                old_picture: 99,
            } => {}
            c => panic!("{c:?}"),
        }
        let mut hide = parse(&msg(NIM_MODIFY, NIF_STATE, 7, 1)).unwrap();
        hide.state = NIS_HIDDEN;
        hide.state_mask = NIS_HIDDEN;
        assert!(matches!(book.apply(&hide), Change::Other));
        assert!(book.icons[0].hidden);
        let del = parse(&msg(NIM_DELETE, 0, 7, 1)).unwrap();
        assert!(matches!(book.apply(&del), Change::Removed(_)));
        assert!(book.icons.is_empty());
    }

    #[test]
    fn unknown_icons_are_learned_from_modify() {
        let mut book = Book::default();
        let tip_only = parse(&msg(NIM_MODIFY, NIF_TIP, 7, 1)).unwrap();
        assert!(matches!(book.apply(&tip_only), Change::Nothing));
        let with_cb = parse(&msg(NIM_MODIFY, NIF_MESSAGE | NIF_ICON, 7, 1)).unwrap();
        assert!(matches!(book.apply(&with_cb), Change::Added(0)));
    }
}
