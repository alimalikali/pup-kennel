//! Asks the kernel about TCP sockets over netlink, the way `ss` does.

use std::{
    io, iter,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    os::fd::OwnedFd,
    time::Duration,
};

use kennel_core::Port;
use rustix::{
    io::Errno,
    net::{
        AddressFamily, RecvFlags, SendFlags, SocketFlags, SocketType, netlink, recv, send, socket_with,
        sockopt::{Timeout, set_socket_timeout},
    },
};

/// Sockets with somebody at the other end. This and [`LISTENING`] are bits, so they can be combined.
pub const CONNECTED: u32 = 1 << 1;
/// Sockets that wait for visitors.
pub const LISTENING: u32 = 1 << 10;

pub const IPV4: u8 = 2;
pub const IPV6: u8 = 10;
const TCP: u8 = 6;

/// Lists IPv4 and IPv6 together. The newer question can only ask for one of them at a time, and the
/// kernel goes through its whole table for each question.
const LIST: u16 = 18;
const LOOK_UP: u16 = 20;
const REFUSED: u16 = 2;
const DONE: u16 = 3;
const REQUEST: u16 = 1;
const DUMP: u16 = 0x300;
const INTERRUPTED: u16 = 0x10;
const HEADER: usize = 16;
const CGROUP_ID: u16 = 21;

/// How often to ask again when sockets came and went while the kernel made its list.
const TRIES: usize = 4;
/// Answers to single questions wait in the socket until they are read, so ask for a few at a time.
const AT_ONCE: usize = 32;

/// What tells one socket from all others, in the form of the kernel's `inet_diag_sockid`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SocketId {
    family: u8,
    raw: [u8; 48],
}

impl SocketId {
    /// An id from addresses alone. Good for reading, but not for [`SockDiag::look_up`].
    pub fn from_addresses(family: u8, local: ([u8; 16], u16), remote: ([u8; 16], u16)) -> Self {
        let mut raw = [0; 48];
        raw[..2].copy_from_slice(&local.1.to_be_bytes());
        raw[2..4].copy_from_slice(&remote.1.to_be_bytes());
        raw[4..20].copy_from_slice(&local.0);
        raw[20..36].copy_from_slice(&remote.0);
        Self { family, raw }
    }

    /// The local port. `None` for a socket without one.
    pub fn port(&self) -> Option<Port> {
        Port::try_from(u16::from_be_bytes([self.raw[0], self.raw[1]])).ok()
    }

    /// The local address.
    pub fn address(&self) -> IpAddr {
        self.read_address(&self.raw[4..20])
    }

    /// This end of a connection, and the other end. For the socket at the other end it is the other way
    /// round, also when an IPv4 visitor is connected to an IPv6 server.
    pub fn ends(&self) -> [SocketAddr; 2] {
        let [a, b, c, d, ..] = self.raw;
        let there = self.read_address(&self.raw[20..36]);
        [(self.address(), [a, b]), (there, [c, d])].map(|(ip, port)| (ip, u16::from_be_bytes(port)).into())
    }

    fn read_address(&self, raw: &[u8]) -> IpAddr {
        let mut address = [0; 16];
        address.copy_from_slice(raw);
        if self.family == IPV6 {
            return Ipv6Addr::from(address).to_canonical();
        }
        let [a, b, c, d, ..] = address;
        Ipv4Addr::new(a, b, c, d).into()
    }
}

/// A TCP socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Socket {
    pub id: SocketId,
    pub listens: bool,
    /// Bytes that the program did not read yet. For a listener, visitors that it did not accept yet.
    pub unread: u32,
    pub uid: u32,
    pub inode: u32,
    /// The cgroup of the program that opened it. 0 when the kernel does not say.
    pub cgroup_id: u64,
}

/// An open line to the kernel.
pub struct SockDiag {
    socket: OwnedFd,
    question: Vec<u8>,
    answer: Vec<u8>,
    sequence: u32,
}

impl SockDiag {
    pub fn new() -> io::Result<Self> {
        let socket = socket_with(
            AddressFamily::NETLINK,
            SocketType::DGRAM,
            SocketFlags::CLOEXEC,
            Some(netlink::SOCK_DIAG),
        )?;
        // The kernel answers at once. If it ever does not, an error is better than a frozen window.
        set_socket_timeout(&socket, Timeout::Recv, Some(Duration::from_secs(1)))?;
        // One answer has at most 32 KB.
        Ok(Self { socket, question: Vec::new(), answer: vec![0; 64 * 1024], sequence: 0 })
    }

    /// List the sockets in these states, IPv4 and IPv6. With `ports`, only the ones with such a local port.
    pub fn list(&mut self, states: u32, ports: &[Port], found: &mut Vec<Socket>) -> io::Result<()> {
        let mut body = vec![0; 52];
        body.extend(states.to_ne_bytes());
        body.extend([0; 4]);
        body.extend(port_filter(ports));
        for _ in 0..TRIES {
            found.clear();
            if !self.list_once(&body, found)? {
                break;
            }
        }
        Ok(())
    }

    /// Returns whether the list was interrupted, so that sockets may be missing.
    fn list_once(&mut self, body: &[u8], found: &mut Vec<Socket>) -> io::Result<bool> {
        self.begin();
        self.add(LIST, REQUEST | DUMP, body);
        send(&self.socket, &self.question, SendFlags::empty())?;
        let sequence = self.sequence;
        let mut interrupted = false;
        loop {
            for (flags, message) in messages(self.receive()?, sequence) {
                interrupted |= flags & INTERRUPTED != 0;
                match message {
                    Message::Socket(socket) => found.push(socket),
                    Message::Done => return Ok(interrupted),
                    Message::Refused(error) => return Err(error.into()),
                }
            }
        }
    }

    /// Ask about single sockets. The ones that are gone are missing in the answer.
    pub fn look_up(&mut self, ids: &[SocketId], found: &mut Vec<Socket>) -> io::Result<()> {
        found.clear();
        for ids in ids.chunks(AT_ONCE) {
            self.begin();
            for id in ids {
                let mut body = [0; 56];
                body[0] = id.family;
                body[1] = TCP;
                body[4..8].copy_from_slice(&u32::MAX.to_ne_bytes());
                body[8..].copy_from_slice(&id.raw);
                self.add(LOOK_UP, REQUEST, &body);
            }
            send(&self.socket, &self.question, SendFlags::empty())?;
            let sequence = self.sequence;
            let mut missing = ids.len();
            while missing > 0 {
                for (_, message) in messages(self.receive()?, sequence) {
                    missing = missing.saturating_sub(1);
                    match message {
                        Message::Socket(socket) => found.push(socket),
                        Message::Done | Message::Refused(Errno::NOENT | Errno::STALE) => {}
                        Message::Refused(error) => return Err(error.into()),
                    }
                }
            }
        }
        Ok(())
    }

    fn begin(&mut self) {
        self.question.clear();
        self.sequence = self.sequence.wrapping_add(1);
    }

    fn add(&mut self, kind: u16, flags: u16, body: &[u8]) {
        self.question.extend(((HEADER + body.len()) as u32).to_ne_bytes());
        self.question.extend(kind.to_ne_bytes());
        self.question.extend(flags.to_ne_bytes());
        self.question.extend(self.sequence.to_ne_bytes());
        self.question.extend([0; 4]);
        self.question.extend(body);
    }

    fn receive(&mut self) -> io::Result<&[u8]> {
        loop {
            match recv(&self.socket, &mut self.answer[..], RecvFlags::empty()) {
                Ok((length, _)) => return Ok(&self.answer[..length]),
                Err(Errno::INTR) => {}
                Err(error) => return Err(error.into()),
            }
        }
    }
}

/// One message of the kernel.
#[derive(Debug, PartialEq, Eq)]
enum Message {
    Socket(Socket),
    Refused(Errno),
    Done,
}

/// The messages in one datagram, with their flags. Messages that answer an earlier question are left
/// out, and so is everything behind a message that is cut off.
fn messages(mut datagram: &[u8], sequence: u32) -> impl Iterator<Item = (u16, Message)> {
    iter::from_fn(move || {
        loop {
            let length = u32_at(datagram, 0)? as usize;
            let message = datagram.get(..length)?;
            let body = message.get(HEADER..)?;
            datagram = datagram.get(length.next_multiple_of(4)..).unwrap_or_default();
            if u32_at(message, 8)? != sequence {
                continue;
            }
            let read = match u16_at(message, 4)? {
                // Both carry an error number, below zero. 0 means that nothing went wrong.
                kind @ (REFUSED | DONE) => match u32_at(body, 0).map_or(0, u32::cast_signed) {
                    error if error < 0 => Message::Refused(
                        Errno::try_from_raw_os_error(error.wrapping_neg()).unwrap_or(Errno::PROTO),
                    ),
                    _ if kind == DONE => Message::Done,
                    _ => continue,
                },
                _ => Message::Socket(read_socket(body)?),
            };
            return Some((u16_at(message, 6)?, read));
        }
    })
}

/// Read an `inet_diag_msg` and the attributes behind it.
fn read_socket(body: &[u8]) -> Option<Socket> {
    const FIXED: usize = 72;
    let mut socket = Socket {
        id: SocketId { family: *body.first()?, raw: body.get(4..52)?.try_into().ok()? },
        listens: 1_u32.checked_shl(u32::from(*body.get(1)?)) == Some(LISTENING),
        unread: u32_at(body, 56)?,
        uid: u32_at(body, 64)?,
        inode: u32_at(body, 68)?,
        cgroup_id: 0,
    };
    let mut attributes = body.get(FIXED..)?;
    while let (Some(length), Some(kind)) = (u16_at(attributes, 0), u16_at(attributes, 2)) {
        let length = usize::from(length);
        if kind == CGROUP_ID {
            let value = attributes.get(4..12)?;
            socket.cgroup_id = u64::from_ne_bytes(value.try_into().ok()?);
        }
        attributes = attributes.get(length.next_multiple_of(4).max(4)..).unwrap_or_default();
    }
    Some(socket)
}

/// A small program for the kernel that lets only sockets with these local ports through. Empty, so
/// without a limit, when there are no ports or too many for a program.
fn port_filter(ports: &[Port]) -> Vec<u8> {
    const PROGRAM: u16 = 1;
    const JUMP: u8 = 1;
    const PORT_IS: u8 = 11;
    /// Bytes for one port: the test, its port, and a jump to the end.
    const STEP: usize = 12;
    if ports.is_empty() || ports.len() > 1000 {
        return Vec::new();
    }
    let mut program = Vec::with_capacity(4 + ports.len() * STEP);
    program.extend(((ports.len() * STEP) as u16).to_ne_bytes());
    program.extend(PROGRAM.to_ne_bytes());
    let mut add = |code: u8, if_true: u8, if_false: u16| {
        program.extend([code, if_true]);
        program.extend(if_false.to_ne_bytes());
    };
    for (index, port) in ports.iter().enumerate() {
        // Going on exactly at the end of the program means yes, and behind it means no.
        add(PORT_IS, 8, STEP as u16);
        add(0, 0, port.get());
        let behind = (ports.len() - 1 - index) * STEP;
        if behind > 0 {
            add(JUMP, 4, behind as u16);
        }
    }
    program
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_ne_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use std::{
        net::{TcpListener, TcpStream},
        os::unix::net::UnixDatagram,
    };

    use super::*;

    fn message(kind: u16, flags: u16, sequence: u32, body: &[u8]) -> Vec<u8> {
        let mut bytes = ((HEADER + body.len()) as u32).to_ne_bytes().to_vec();
        bytes.extend(kind.to_ne_bytes());
        bytes.extend(flags.to_ne_bytes());
        bytes.extend(sequence.to_ne_bytes());
        bytes.extend([0; 4]);
        bytes.extend(body);
        bytes.resize(bytes.len().next_multiple_of(4), 0);
        bytes
    }

    fn listener(port: u16, waiting: u32, cgroup_id: u64) -> Vec<u8> {
        let mut body = vec![IPV4, 10, 0, 0];
        body.extend(port.to_be_bytes());
        body.extend([0, 0, 127, 0, 0, 1]);
        body.resize(56, 0);
        for number in [waiting, 128, 1000, 4711] {
            body.extend(number.to_ne_bytes());
        }
        // An attribute of one byte, padded to four, and then the cgroup.
        body.extend([5, 0, 8, 0, 3, 0, 0, 0, 12, 0, 21, 0]);
        body.extend(cgroup_id.to_ne_bytes());
        body
    }

    #[test]
    fn reads_several_messages_from_one_datagram() {
        let datagram = [
            message(LIST, 2, 9, &listener(3000, 2, 77)),
            message(LIST, 2, 8, &listener(1, 0, 1)),
            message(LIST, 2 | INTERRUPTED, 9, &listener(5173, 0, 78)),
            message(DONE, 2, 9, &0_i32.to_ne_bytes()),
        ]
        .concat();
        let read: Vec<_> = messages(&datagram, 9).collect();
        let (flags, Message::Socket(first)) = &read[0] else { panic!("{read:?}") };
        assert_eq!(
            (*flags, first.id.port().unwrap().get(), first.id.address()),
            (2, 3000, [127, 0, 0, 1].into())
        );
        assert_eq!((first.listens, first.unread, first.uid), (true, 2, 1000));
        assert_eq!((first.inode, first.cgroup_id), (4711, 77));
        assert_eq!(read[1].0 & INTERRUPTED, INTERRUPTED);
        assert_eq!(read[2].1, Message::Done);
        assert_eq!(read.len(), 3, "the answer to an earlier question is left out");
    }

    #[test]
    fn the_two_ends_of_a_connection_fit_together() {
        let address = |ip: &str| match ip.parse().unwrap() {
            IpAddr::V4(ip) => {
                let mut raw = [0; 16];
                raw[..4].copy_from_slice(&ip.octets());
                raw
            }
            IpAddr::V6(ip) => ip.octets(),
        };
        let id = |family, (here, port): (&str, u16), (there, other): (&str, u16)| {
            SocketId::from_addresses(family, (address(here), port), (address(there), other))
        };
        let visitor = id(IPV4, ("127.0.0.1", 40_000), ("127.0.0.2", 3000));
        assert_eq!(visitor.ends(), ["127.0.0.1:40000", "127.0.0.2:3000"].map(|end| end.parse().unwrap()));
        for server in [
            id(IPV4, ("127.0.0.2", 3000), ("127.0.0.1", 40_000)),
            id(IPV6, ("::ffff:127.0.0.2", 3000), ("::ffff:127.0.0.1", 40_000)),
        ] {
            let [here, there] = server.ends();
            assert_eq!(visitor.ends(), [there, here]);
        }
        let page = id(IPV6, ("::1", 40_000), ("::1", 3000)).ends();
        assert_eq!(page, ["[::1]:40000", "[::1]:3000"].map(|end| end.parse().unwrap()));
    }

    #[test]
    fn a_refusal_carries_its_reason() {
        for kind in [REFUSED, DONE] {
            let datagram = message(kind, 0, 1, &(-2_i32).to_ne_bytes());
            assert_eq!(messages(&datagram, 1).next(), Some((0, Message::Refused(Errno::NOENT))));
        }
    }

    #[test]
    fn broken_answers_end_the_reading() {
        let good = message(LIST, 0, 1, &listener(3000, 0, 1));
        for length in 0..good.len() {
            assert_eq!(messages(&good[..length], 1).count(), 0, "{length}");
        }
        assert_eq!(messages(&[0; 64], 0).count(), 0);
        assert_eq!(messages(&message(LIST, 0, 1, &[0; 71]), 1).count(), 0);
    }

    #[test]
    fn nonsense_in_an_answer_does_no_harm() {
        let refusal = |error: i32| message(REFUSED, 0, 1, &error.to_ne_bytes());
        let good = [message(LIST, 2, 1, &listener(3000, 2, 77)), refusal(-2)].concat();
        for at in 0..good.len() {
            for value in [0, 1, 32, 127, 128, 255] {
                let mut broken = good.clone();
                broken[at] = value;
                messages(&broken, 1).for_each(drop);
            }
        }
        assert_eq!(messages(&refusal(i32::MIN), 1).next(), Some((0, Message::Refused(Errno::PROTO))));
    }

    #[test]
    fn asks_again_after_an_interrupted_list() {
        // The other end of this pair stands in for the kernel. Its answers wait before the questions come.
        let (socket, kernel) = UnixDatagram::pair().unwrap();
        let answer = |sequence, flags, ports: [u16; 2]| {
            for port in ports {
                kernel.send(&message(LIST, flags, sequence, &listener(port, 0, 1))).unwrap();
            }
            kernel.send(&message(DONE, flags, sequence, &[0; 4])).unwrap();
        };
        answer(1, 2 | INTERRUPTED, [3000, 3001]);
        answer(2, 2, [3000, 3002]);
        let mut diag = SockDiag { socket: socket.into(), ..SockDiag::new().unwrap() };
        let mut found = Vec::new();
        diag.list(LISTENING, &[], &mut found).unwrap();
        let ports: Vec<_> = found.iter().filter_map(|it| it.id.port()).map(Port::get).collect();
        assert_eq!(ports, [3000, 3002]);
    }

    #[test]
    fn the_kernel_lists_and_filters_sockets() {
        let mut diag = SockDiag::new().unwrap();
        let listeners: Vec<_> = (0..3).map(|_| TcpListener::bind("127.0.0.1:0").unwrap()).collect();
        let ports: Vec<Port> =
            listeners.iter().map(|it| it.local_addr().unwrap().port().try_into().unwrap()).collect();
        let _clients: Vec<_> =
            listeners.iter().map(|it| TcpStream::connect(it.local_addr().unwrap()).unwrap()).collect();
        let mut found = Vec::new();
        for some in [&ports[..], &ports[..2], &ports[2..]] {
            diag.list(LISTENING | CONNECTED, some, &mut found).unwrap();
            let mut seen: Vec<_> = found.iter().map(|it| (it.id.port().unwrap(), it.listens)).collect();
            seen.sort_unstable();
            let mut expected: Vec<_> = some.iter().flat_map(|&port| [(port, false), (port, true)]).collect();
            expected.sort_unstable();
            assert_eq!(seen, expected);
        }
        diag.list(LISTENING, &[], &mut found).unwrap();
        for port in &ports {
            let socket = found.iter().find(|it| it.id.port() == Some(*port)).unwrap();
            assert_eq!((socket.listens, socket.unread), (true, 1), "one visitor waits");
        }
    }

    #[test]
    fn single_sockets_are_found_until_they_are_gone() {
        let mut diag = SockDiag::new().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let clients: Vec<_> = (0..40).map(|_| TcpStream::connect(address).unwrap()).collect();
        let mut found = Vec::new();
        diag.list(CONNECTED, &[address.port().try_into().unwrap()], &mut found).unwrap();
        assert_eq!(found.len(), 40);
        let ids: Vec<_> = found.iter().map(|socket| socket.id).collect();
        let mut again = Vec::new();
        diag.look_up(&ids, &mut again).unwrap();
        assert_eq!(again, found);
        drop((clients, listener));
        diag.look_up(&ids, &mut again).unwrap();
        assert_eq!(again, []);
    }
}
