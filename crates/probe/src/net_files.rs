//! Reads `/proc/net/tcp` and `/proc/net/tcp6`, for kernels that refuse netlink.

use crate::{
    files::number,
    sock_diag::{IPV4, IPV6, LISTENING, Socket, SocketId},
};

/// Add the sockets in these states to `found`.
pub fn read(text: &[u8], states: u32, found: &mut Vec<Socket>) {
    found.extend(text.split(|&byte| byte == b'\n').skip(1).filter_map(|line| read_line(line, states)));
}

fn read_line(line: &[u8], states: u32) -> Option<Socket> {
    let mut fields = line.split(|&byte| byte == b' ').filter(|field| !field.is_empty());
    let (family, local) = address(fields.nth(1)?)?;
    let (_, remote) = address(fields.next()?)?;
    let state = 1_u32.checked_shl(hex(fields.next()?)?)?;
    if state & states == 0 {
        return None;
    }
    Some(Socket {
        id: SocketId::from_addresses(family, local, remote),
        listens: state == LISTENING,
        unread: hex(fields.next()?.get(9..)?)?,
        uid: number(fields.nth(2)?) as u32,
        inode: number(fields.nth(1)?) as u32,
        cgroup_id: 0,
    })
}

/// Family, address and port from `0100007F:0BB8`.
fn address(text: &[u8]) -> Option<(u8, ([u8; 16], u16))> {
    let colon = text.iter().position(|&byte| byte == b':')?;
    let (digits, port) = (text.get(..colon)?, hex(text.get(colon + 1..)?)?);
    let mut address = [0; 16];
    // Each group of eight digits is a number in the order of this processor.
    for (bytes, digits) in address.chunks_exact_mut(4).zip(digits.chunks(8)) {
        bytes.copy_from_slice(&hex(digits)?.to_ne_bytes());
    }
    Some((if digits.len() > 8 { IPV6 } else { IPV4 }, (address, port as u16)))
}

fn hex(digits: &[u8]) -> Option<u32> {
    u32::from_str_radix(str::from_utf8(digits).ok()?, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sock_diag::CONNECTED;

    const HEAD: &str =
        "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";

    #[test]
    #[cfg(target_endian = "little")]
    fn reads_both_families() {
        let v4 = format!(
            "{HEAD}   0: 0100007F:0BB8 00000000:0000 0A 00000000:00000003 00:00000000 00000000  1000        0 3108 2 0 100 0 0 10 0\n\
             \u{20}  1: 0100007F:0BB8 0100007F:A822 06 00000000:00000000 03:000011DD 00000000     0        0 0 3 0\n\
             \u{20}  2: 0100007F:0BB8 0100007F:D364 01 0000014A:0000012C 00:00000000 00000000  1000        0 6238 1 0\n"
        );
        let v6 = format!(
            "{HEAD}   0: 00000000000000000000000000000000:1435 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000    33        0 99 1 0\n\
             \u{20}  1: 00000000000000000000000001000000:1436 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000    33        0 98 1 0\n\
             broken\n"
        );
        let mut found = Vec::new();
        read(v4.as_bytes(), LISTENING, &mut found);
        read(v6.as_bytes(), LISTENING, &mut found);
        let seen: Vec<_> = found
            .iter()
            .map(|it| (it.id.address().to_string(), it.id.port().unwrap().get(), it.unread, it.uid, it.inode))
            .collect();
        let expected =
            [("127.0.0.1", 3000, 3, 1000, 3108), ("::", 5173, 0, 33, 99), ("::1", 5174, 0, 33, 98)];
        assert_eq!(
            seen,
            expected.map(|(ip, port, unread, uid, inode)| (ip.to_owned(), port, unread, uid, inode))
        );

        found.clear();
        read(v4.as_bytes(), CONNECTED, &mut found);
        assert_eq!(found.iter().map(|it| (it.listens, it.unread)).collect::<Vec<_>>(), [(false, 300)]);
    }
}
