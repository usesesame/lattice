use super::{LinuxDisplayBackend, linux_backend, wayland::IdleWatch};
use std::time::Duration;

pub struct LastInput(Option<IdleWatch>);

impl LastInput {
    pub fn watch() -> Self {
        let ours = std::env::var_os("WAYLAND_SOCKET").is_none()
            && linux_backend() == LinuxDisplayBackend::Wayland;
        Self(ours.then(IdleWatch::start).flatten())
    }

    pub fn idle_for(&self) -> Option<Duration> {
        self.0.as_ref()?.idle_for()
    }
}

#[cfg(test)]
mod tests {
    use super::LastInput;
    use std::os::fd::AsRawFd;
    use std::process::Command;

    #[test]
    fn watching_leaves_an_inherited_connection_for_the_window() {
        if std::env::var_os("WAYLAND_SOCKET").is_some() {
            assert_eq!(LastInput::watch().idle_for(), None);
            assert!(std::env::var_os("WAYLAND_SOCKET").is_some());
            return;
        }
        let (socket, _desktop) = std::os::unix::net::UnixStream::pair().unwrap();
        rustix::io::fcntl_setfd(&socket, rustix::io::FdFlags::empty()).unwrap();
        let name =
            "platform::last_input::tests::watching_leaves_an_inherited_connection_for_the_window";
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name])
            .env("WAYLAND_SOCKET", socket.as_raw_fd().to_string())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&child.stdout);
        assert!(
            child.status.success() && said.contains("1 passed"),
            "{said}"
        );
    }
}
