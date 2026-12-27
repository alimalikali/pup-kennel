use std::{fs, io, path::Path};

use kennel_core::{Check, Verdict};

use crate::{sock_diag::SockDiag, visits::names_owners};

/// What `kennel doctor` says about reading this laptop: ports, pressure figures and swap.
pub fn checks() -> Vec<Check> {
    let proc = Path::new("/proc");
    let owners = SockDiag::new().and_then(|mut netlink| names_owners(&mut netlink));
    vec![ports(proc, owners), pressure(proc), swap(proc)]
}

fn ports(proc: &Path, owners: io::Result<bool>) -> Check {
    let (verdict, note) = match owners {
        Ok(true) => (Verdict::Good, "Linux says which project opened each port.".to_owned()),
        Ok(false) => (
            Verdict::Limited,
            "Linux does not say which project opened a port, so projects can't sleep. The kernel needs the \
             option CONFIG_SOCK_CGROUP_DATA, which every Ubuntu and Linux Mint kernel has."
                .to_owned(),
        ),
        Err(error) if fs::File::open(proc.join("net/tcp")).is_ok() => (
            Verdict::Limited,
            format!(
                "Linux refused the fast list of ports ({error}). The slow one works, but projects can't sleep."
            ),
        ),
        Err(error) => (Verdict::Missing, format!("Linux does not show which ports are in use ({error}).")),
    };
    Check { what: "Ports", verdict, note }
}

fn pressure(proc: &Path) -> Check {
    // The file is there on some kernels that don't fill it, and then reading it fails.
    let (verdict, note) = if fs::read(proc.join("pressure/memory")).is_ok_and(|text| !text.is_empty()) {
        (Verdict::Good, "Linux says how much work has to wait.")
    } else {
        (
            Verdict::Limited,
            "Linux does not say how much work has to wait, so Kennel only judges by how full the memory is. \
             To turn it on, add psi=1 to the kernel's start options.",
        )
    };
    Check { what: "Pressure", verdict, note: note.to_owned() }
}

fn swap(proc: &Path) -> Check {
    let text = fs::read(proc.join("meminfo")).unwrap_or_default();
    let (_, swap) = crate::machine::memory(&text);
    let gigabytes = |bytes: u64| bytes as f64 / f64::from(1 << 30);
    let (verdict, note) = if swap.total == 0 {
        (
            Verdict::Limited,
            "There is no swap, so a sleeping project keeps its memory. A swap file of 4 GB is enough."
                .to_owned(),
        )
    } else {
        let (free, total) = (gigabytes(swap.free()), gigabytes(swap.total));
        (Verdict::Good, format!("{free:.1} of {total:.1} GB are free for the memory of sleeping projects."))
    };
    Check { what: "Swap", verdict, note }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::tree;

    fn refused() -> io::Result<bool> {
        Err(io::ErrorKind::PermissionDenied.into())
    }

    #[test]
    fn says_what_works() {
        let proc = tree(&[
            ("pressure/memory", "some avg10=0.00\n"),
            ("meminfo", "SwapTotal: 4194304 kB\nSwapFree: 3145728 kB\n"),
        ]);
        assert_eq!(ports(proc.path(), Ok(true)).verdict, Verdict::Good);
        assert_eq!(pressure(proc.path()).verdict, Verdict::Good);
        let swap = swap(proc.path());
        assert_eq!((swap.verdict, &swap.note[..17]), (Verdict::Good, "3.0 of 4.0 GB are"));
    }

    #[test]
    fn says_what_is_missing() {
        let empty = tree(&[]);
        assert_eq!(ports(empty.path(), Ok(false)).verdict, Verdict::Limited);
        assert_eq!(ports(empty.path(), refused()).verdict, Verdict::Missing);
        assert_eq!(ports(tree(&[("net/tcp", "")]).path(), refused()).verdict, Verdict::Limited);
        assert_eq!(pressure(empty.path()).verdict, Verdict::Limited);
        assert_eq!(swap(empty.path()).verdict, Verdict::Limited);
    }

    #[test]
    fn looks_at_three_things_on_this_machine() {
        let checks = checks();
        assert_eq!(checks.iter().map(|check| check.what).collect::<Vec<_>>(), ["Ports", "Pressure", "Swap"]);
        assert_eq!(checks[0].verdict, Verdict::Good, "{checks:?}");
    }
}
