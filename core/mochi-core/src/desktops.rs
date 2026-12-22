//! Virtual desktops as Explorer keeps them in the registry: which there are, their names, and which is shown.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Desktop {
    /// Its GUID as text, `XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX`; empty when Windows has not written it down, which
    /// it does only once there are two.
    pub id: String,
    pub name: String,
}

/// Every virtual desktop, in Task View's order; there is always one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Desktops {
    pub list: Vec<Desktop>,
    /// The one shown, as an index in `list`.
    pub current: usize,
}

impl Default for Desktops {
    fn default() -> Self {
        Self { list: vec![Desktop { id: String::new(), name: "Desktop 1".into() }], current: 0 }
    }
}

impl Desktops {
    /// Reads Explorer's values: `ids`, the desktops' GUIDs one after the other, `current`, the GUID of the one shown,
    /// and `name`, the name the user gave a desktop.
    pub fn read(ids: Option<&[u8]>, current: Option<&[u8]>, name: impl Fn(&str) -> Option<String>) -> Self {
        let current = current.and_then(guid_text);
        let mut ids: Vec<String> =
            ids.unwrap_or_default().as_chunks::<16>().0.iter().filter_map(|id| guid_text(id)).collect();
        if ids.is_empty() {
            ids.push(current.clone().unwrap_or_default());
        }
        let shown = current.and_then(|current| ids.iter().position(|id| *id == current)).unwrap_or(0);
        let named = |(i, id): (usize, String)| {
            let given = name(&id).map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
            Desktop { name: given.unwrap_or_else(|| format!("Desktop {}", i + 1)), id }
        };
        Self { list: ids.into_iter().enumerate().map(named).collect(), current: shown }
    }

    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.list.iter().position(|desktop| desktop.id.eq_ignore_ascii_case(id))
    }

    /// How many desktops to the right (left below zero) of the one shown the `number`th is, counted from 1.
    pub fn steps_to(&self, number: usize) -> Option<isize> {
        let index = number.checked_sub(1).filter(|index| *index < self.list.len())?;
        Some(index as isize - self.current as isize)
    }
}

/// A GUID's 16 bytes, as Windows stores them, as text.
pub fn guid_text(bytes: &[u8]) -> Option<String> {
    let b: &[u8; 16] = bytes.try_into().ok()?;
    let first = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let second = u16::from_le_bytes([b[4], b[5]]);
    let third = u16::from_le_bytes([b[6], b[7]]);
    let rest: String = b[10..].iter().map(|byte| format!("{byte:02X}")).collect();
    Some(format!("{first:08X}-{second:04X}-{third:04X}-{:02X}{:02X}-{rest}", b[8], b[9]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: [u8; 16] = [0x91, 0x6A, 0xC3, 0x95, 0x97, 0xCD, 0x49, 0xAE, 0xCA, 0xE8, 0x9A, 0xD5, 0xA3, 0xF6, 0x9F, 1];
    const B: [u8; 16] = [2; 16];

    #[test]
    fn reads_explorers_values() {
        let ids = [A, B].concat();
        let name = |id: &str| (id == "02020202-0202-0202-0202-020202020202").then(|| " Work ".to_string());
        let desktops = Desktops::read(Some(&ids), Some(&B), name);
        assert_eq!(desktops.list[0].id, "95C36A91-CD97-AE49-CAE8-9AD5A3F69F01");
        let names: Vec<&str> = desktops.list.iter().map(|d| d.name.as_str()).collect();
        assert_eq!((names, desktops.current), (vec!["Desktop 1", "Work"], 1));
        assert_eq!(desktops.index_of("95c36a91-cd97-ae49-cae8-9ad5a3f69f01"), Some(0));
        assert_eq!((desktops.steps_to(1), desktops.steps_to(2)), (Some(-1), Some(0)));
        assert_eq!((desktops.steps_to(0), desktops.steps_to(3)), (None, None));
    }

    #[test]
    fn one_desktop_is_not_written_down() {
        assert_eq!(Desktops::read(None, None, |_| None), Desktops::default());
        let odd = Desktops::read(Some(&A[..9]), Some(&B), |_| None);
        assert_eq!((odd.list.len(), odd.current), (1, 0));
    }
}
