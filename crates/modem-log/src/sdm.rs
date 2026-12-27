// SPDX-License-Identifier: GPL-2.0-or-later
//! Packets of the diagnostic channel (`SDM`).
//!
//! `7f, u16 length + 3, 0, u16 length, u16 sequence, direction, group, command,
//! u32 time, payload, 7e`, little endian. The length counts from itself to the
//! end mark.

const START: u8 = 0x7f;
const END: u8 = 0x7e;
const HEADER: usize = 15;

const TO_MODEM: u8 = 0xa0;
const FROM_MODEM: u8 = 0xa1;
const GROUP_CONTROL: u8 = 0x00;
const GROUP_TRACE: u8 = 0x05;
const TRACE_TEXT: u8 = 0x90;

const CMD_START: u8 = 0x00;
const CMD_UPDATE_PERIOD: u8 = 0x06;
const CMD_OPEN: u8 = 0x0e;
const CMD_TRACE_START: u8 = 0x50;
const CMD_TRACE_TABLE: u8 = 0x56;

/// The modem ignores a start command without this, as sent by Google's `dmd`.
const START_KEY: [u8; 4] = [0x00, 0x6f, 0x6f, 0x47];

fn command(cmd: u8, payload: &[u8]) -> Vec<u8> {
    let len = (payload.len() + 11) as u16;
    let mut p = vec![START];
    p.extend((len + 3).to_le_bytes());
    p.push(0);
    p.extend(len.to_le_bytes());
    p.extend([0, 0, TO_MODEM, GROUP_CONTROL, cmd, 0, 0, 0, 0]);
    p.extend(payload);
    p.push(END);
    p
}

/// The commands that start the log.
pub fn start() -> Vec<Vec<u8>> {
    vec![
        command(CMD_OPEN, &[0]),
        command(CMD_START, &START_KEY),
        command(CMD_UPDATE_PERIOD, &[5]),
        command(CMD_TRACE_TABLE, &[]),
    ]
}

/// The modem answers this with the text since the last time, and sends no text
/// on its own.
pub fn request_text() -> Vec<Vec<u8>> {
    vec![
        command(CMD_TRACE_START, &[1]),
        command(CMD_TRACE_START, &[2]),
    ]
}

/// Cuts a byte stream into packets. A packet can span two reads.
#[derive(Default)]
pub struct Reader {
    buf: Vec<u8>,
}

impl Reader {
    pub fn push(&mut self, data: &[u8]) {
        self.buf.extend(data);
    }

    pub fn next_packet(&mut self) -> Option<Vec<u8>> {
        loop {
            let skip = self.buf.iter().position(|&b| b == START)?;
            self.buf.drain(..skip);
            if self.buf.len() < 3 {
                return None;
            }
            let total = u16::from_le_bytes([self.buf[1], self.buf[2]]) as usize + 2;
            if total <= HEADER {
                self.buf.drain(..1);
                continue;
            }
            if self.buf.len() < total {
                return None;
            }
            if self.buf[total - 1] != END {
                self.buf.drain(..1);
                continue;
            }
            return Some(self.buf.drain(..total).collect());
        }
    }
}

/// The records of a text log packet, or `None` for any other packet.
pub fn trace(packet: &[u8]) -> Option<&[u8]> {
    if packet.len() <= HEADER || packet[8..11] != [FROM_MODEM, GROUP_TRACE, TRACE_TEXT] {
        return None;
    }
    Some(&packet[HEADER..packet.len() - 1])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As recorded from `dmd` on a Pixel 9 Pro XL.
    #[test]
    fn start_matches_the_vendor() {
        let all = start();
        assert_eq!(
            all[0],
            [0x7f, 0x0f, 0, 0, 0x0c, 0, 0, 0, 0xa0, 0, 0x0e, 0, 0, 0, 0, 0, 0x7e]
        );
        assert_eq!(
            all[1],
            [0x7f, 0x12, 0, 0, 0x0f, 0, 0, 0, 0xa0, 0, 0, 0, 0, 0, 0, 0, 0x6f, 0x6f, 0x47, 0x7e]
        );
        assert_eq!(
            all[3],
            [0x7f, 0x0e, 0, 0, 0x0b, 0, 0, 0, 0xa0, 0, 0x56, 0, 0, 0, 0, 0x7e]
        );
    }

    #[test]
    fn packets_survive_any_split() {
        let one = command(CMD_OPEN, &[0]);
        let two = command(CMD_START, &START_KEY);
        let mut stream = vec![1, 2, 3];
        stream.extend(&one);
        stream.extend([0x7f, 0xff]);
        stream.truncate(stream.len() - 2);
        stream.extend(&two);
        for size in 1..stream.len() {
            let mut r = Reader::default();
            let mut got = Vec::new();
            for part in stream.chunks(size) {
                r.push(part);
                while let Some(p) = r.next_packet() {
                    got.push(p);
                }
            }
            assert_eq!(got, [one.clone(), two.clone()], "split at {size}");
        }
    }
}
