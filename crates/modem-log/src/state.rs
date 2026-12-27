// SPDX-License-Identifier: GPL-2.0-or-later
//! The state that the modem reports all the time, one line for each change.
//!
//! The names of the messages are from SCAT, <https://github.com/fgsect/scat>.
//! The values are shown as they are, as their format depends on the firmware.

use std::collections::HashMap;
use std::fmt::Write;

/// Start byte, two lengths, sequence number, direction, group, command, time.
const HEADER: usize = 15;
const FROM_MODEM: u8 = 0xa1;
const GROUP_COMMON: u8 = 1;
const GROUP_LTE: u8 = 2;
const MAX_BYTES: usize = 48;

pub struct Change {
    pub time_ms: u32,
    pub source: String,
    pub values: String,
}

/// Remembers the last message of each kind.
#[derive(Default)]
pub struct State(HashMap<(u8, u8), Vec<u8>>);

impl State {
    pub fn update(&mut self, packet: &[u8]) -> Option<Change> {
        if packet.len() <= HEADER || packet[8] != FROM_MODEM {
            return None;
        }
        let (radio, group, cmd) = (packet[9] >> 4, packet[9] & 0xf, packet[10]);
        let (kind, name) = match group {
            GROUP_COMMON => ("common", common(cmd)),
            GROUP_LTE => ("lte", lte(cmd)),
            _ => return None,
        };
        let data = &packet[HEADER..packet.len() - 1];
        let last = self.0.entry((packet[9], cmd)).or_default();
        if last == data {
            return None;
        }
        *last = data.to_vec();

        let name = name.map_or_else(|| format!("{cmd:#04x}"), str::to_owned);
        let mut values = String::new();
        for b in data.iter().take(MAX_BYTES) {
            let _ = write!(values, "{b:02x}");
        }
        if data.len() > MAX_BYTES {
            let _ = write!(values, "... ({} bytes)", data.len());
        }
        Some(Change {
            time_ms: u32::from_le_bytes([packet[11], packet[12], packet[13], packet[14]]),
            source: format!("radio {radio} {kind} {name}"),
            values,
        })
    }
}

fn common(cmd: u8) -> Option<&'static str> {
    Some(match cmd {
        0x00 => "basic info",
        0x01 => "cell info",
        0x02 => "data info",
        0x03 => "signaling info",
        0x04 => "sms info",
        0x05 => "hplmn timer info",
        0x06 => "multi signaling info",
        0x08 => "nr rrc signaling info",
        0x09 => "nr nas signaling info",
        0x0a => "pc5 signaling info",
        _ => return None,
    })
}

fn lte(cmd: u8) -> Option<&'static str> {
    Some(match cmd {
        0x00 => "phy status",
        0x01 => "phy cell search meas",
        0x02 => "phy ncell info",
        0x04 => "phy system info",
        0x05 => "phy channel quality info",
        0x06 => "phy parameter",
        0x07 => "phy phich info",
        0x08 => "phy throughput info",
        0x09 => "rx signal qual info",
        0x0a => "phy phich ttib info",
        0x0b => "phy pusch ttib info",
        0x10 => "l1 rf",
        0x11 => "l1 sync",
        0x12 => "l1 downlink",
        0x13 => "l1 uplink",
        0x14 => "l1 drx config",
        0x15 => "l1 event",
        0x16 => "l1 pusch stats",
        0x17 => "l1 rach attempt",
        0x18 => "l1 meas config",
        0x19 => "l1 secondary cell info",
        0x1a => "l1 otdoa meas info",
        0x1b => "l1 downlink info 2",
        0x20 => "l1 rf blackout time",
        0x21 => "l1 sar mtpl",
        0x22 => "l1 ant selection",
        0x30 => "l2 ul specific param",
        0x31 => "l2 dl sch config",
        0x32 => "l2 ul sch config",
        0x33 => "l2 time alignment timer",
        0x34 => "l2 phr config",
        0x35 => "l2 preamble info",
        0x36 => "l2 power ramping step",
        0x37 => "l2 ra supervision info",
        0x38 => "l2 max harq msg3 tx",
        0x39 => "l2 rach info",
        0x3a => "l2 rnti info",
        0x3b => "l2 ra failure info",
        0x3c => "l2 ul sync stat info",
        0x3d => "l2 d sr status",
        0x3e => "l2 buffer stat info",
        0x3f => "l2 mac tput info",
        0x40 => "l2 rb info",
        0x41 => "l2 rlc status info",
        0x42 => "l2 pdcp ul info",
        0x43 => "l2 pdcp dl info",
        0x44 => "l2 rohc conf info",
        0x45 => "l2 rohc ul info",
        0x46 => "l2 rohc dl info",
        0x47 => "l2 tti bundling",
        0x48 => "l2 mac control element",
        0x49 => "l2 timer state",
        0x4a => "l2 bsr statistics",
        0x4b => "l2 rlc statistics",
        0x4c => "l2 pdcp statistics",
        0x50 => "rrc serving cell",
        0x51 => "rrc status",
        0x52 => "rrc ota packet",
        0x53 => "rrc timer",
        0x54 => "rrc asn version",
        0x55 => "rrc rach msg",
        0x56 => "rrc timer state info",
        0x57 => "rrc event",
        0x58 => "nas sim data",
        0x59 => "nas status variable",
        0x5a => "nas emm message",
        0x5b => "nas eps bearer context",
        0x5c => "nas eps bearer qos",
        0x5d => "nas pdp",
        0x5e => "nas ip",
        0x5f => "nas esm message",
        0x60 => "data throughput info",
        0x61 => "data timing info",
        0x62 => "data handover stat",
        0x63 => "data call drop",
        0x64 => "nas tin info",
        0x65 => "nas attempt info",
        0x66 => "nas emm timer state info",
        0x67 => "nas esm timer state info",
        0x70 => "volte tx packet info",
        0x71 => "volte rx packet info",
        0x72 => "volte tx overall stat info",
        0x73 => "volte rx overall stat info",
        0x74 => "volte tx rtp stat info",
        0x75 => "volte rx rtp stat info",
        0x76 => "volte rx rtp frame info",
        0x77 => "volte rtp call stats",
        0x78 => "volte tx rtp info",
        0x79 => "volte rx rtp info",
        0x80 => "rrc mbms svc info",
        0x90 => "rf status rx mode info",
        0x91 => "rf status sensor info",
        0x92 => "rf status tx swap info",
        0x93 => "rf status rf pwr info",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(group: u8, cmd: u8, data: &[u8]) -> Vec<u8> {
        let mut p = vec![0x7f, 0, 0, 0, 0, 0, 0, 0, FROM_MODEM, group, cmd];
        p.extend(1500u32.to_le_bytes());
        p.extend(data);
        p.push(0x7e);
        p
    }

    #[test]
    fn only_changes_are_reported() {
        let mut s = State::default();
        let c = s.update(&packet(0x22, 0x51, &[1])).unwrap();
        assert_eq!(c.time_ms, 1500);
        assert_eq!(c.source, "radio 2 lte rrc status");
        assert_eq!(c.values, "01");
        assert!(s.update(&packet(0x22, 0x51, &[1])).is_none());
        assert!(s.update(&packet(0x42, 0x51, &[1])).is_some());
        assert!(s.update(&packet(0x22, 0x51, &[2])).is_some());
    }

    #[test]
    fn other_groups_are_ignored() {
        assert!(State::default().update(&packet(0x05, 0x90, &[1])).is_none());
        assert!(State::default().update(&[0x7f, 0, 0]).is_none());
    }
}
