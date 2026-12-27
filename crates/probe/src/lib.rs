//! Reads processes, ports and laptop numbers straight from the Linux kernel, without starting other
//! programs and without root.

mod files;
mod processes;
mod stat;
