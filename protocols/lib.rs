//! Silica's interfaces, for the build script of a package that uses some:
//!
//! ```no_run
//! idlc::build(&silica_interfaces::sources(&["silica/net/tcp.idl"]));
//! ```
//!
//! A package takes them from this one, which it names as it names its other
//! dependencies, and not from a directory beside its own: what a build script
//! runs with need not reach any.

/// Every interface: the file's path in this directory, and what it says.
pub const ALL: &[(&str, &str)] = &[
    ("sample/echo.idl", include_str!("sample/echo.idl")),
    (
        "silica/app/activation.idl",
        include_str!("silica/app/activation.idl"),
    ),
    (
        "silica/audio/device.idl",
        include_str!("silica/audio/device.idl"),
    ),
    (
        "silica/audio/mixer.idl",
        include_str!("silica/audio/mixer.idl"),
    ),
    (
        "silica/block/device.idl",
        include_str!("silica/block/device.idl"),
    ),
    (
        "silica/block/partitions.idl",
        include_str!("silica/block/partitions.idl"),
    ),
    (
        "silica/browser/net.idl",
        include_str!("silica/browser/net.idl"),
    ),
    (
        "silica/browser/tab.idl",
        include_str!("silica/browser/tab.idl"),
    ),
    (
        "silica/camera/device.idl",
        include_str!("silica/camera/device.idl"),
    ),
    (
        "silica/console/port.idl",
        include_str!("silica/console/port.idl"),
    ),
    (
        "silica/console/terminal.idl",
        include_str!("silica/console/terminal.idl"),
    ),
    (
        "silica/device/manager.idl",
        include_str!("silica/device/manager.idl"),
    ),
    (
        "silica/display/device.idl",
        include_str!("silica/display/device.idl"),
    ),
    (
        "silica/entropy/device.idl",
        include_str!("silica/entropy/device.idl"),
    ),
    (
        "silica/entropy/source.idl",
        include_str!("silica/entropy/source.idl"),
    ),
    (
        "silica/fs/directory.idl",
        include_str!("silica/fs/directory.idl"),
    ),
    ("silica/fs/file.idl", include_str!("silica/fs/file.idl")),
    ("silica/fs/seal.idl", include_str!("silica/fs/seal.idl")),
    (
        "silica/fs/volumes.idl",
        include_str!("silica/fs/volumes.idl"),
    ),
    (
        "silica/gpu/buffer.idl",
        include_str!("silica/gpu/buffer.idl"),
    ),
    (
        "silica/gpu/context.idl",
        include_str!("silica/gpu/context.idl"),
    ),
    (
        "silica/gpu/device.idl",
        include_str!("silica/gpu/device.idl"),
    ),
    ("silica/gpu/fence.idl", include_str!("silica/gpu/fence.idl")),
    (
        "silica/input/device.idl",
        include_str!("silica/input/device.idl"),
    ),
    (
        "silica/log/reader.idl",
        include_str!("silica/log/reader.idl"),
    ),
    (
        "silica/media/decoder.idl",
        include_str!("silica/media/decoder.idl"),
    ),
    (
        "silica/media/session.idl",
        include_str!("silica/media/session.idl"),
    ),
    (
        "silica/net/device.idl",
        include_str!("silica/net/device.idl"),
    ),
    ("silica/net/dns.idl", include_str!("silica/net/dns.idl")),
    ("silica/net/tcp.idl", include_str!("silica/net/tcp.idl")),
    ("silica/net/udp.idl", include_str!("silica/net/udp.idl")),
    (
        "silica/pkg/loader.idl",
        include_str!("silica/pkg/loader.idl"),
    ),
    ("silica/pkg/store.idl", include_str!("silica/pkg/store.idl")),
    (
        "silica/power/manager.idl",
        include_str!("silica/power/manager.idl"),
    ),
    (
        "silica/proc/launcher.idl",
        include_str!("silica/proc/launcher.idl"),
    ),
    (
        "silica/remote/session.idl",
        include_str!("silica/remote/session.idl"),
    ),
    (
        "silica/session/manager.idl",
        include_str!("silica/session/manager.idl"),
    ),
    (
        "silica/session/picker.idl",
        include_str!("silica/session/picker.idl"),
    ),
    (
        "silica/system/manager.idl",
        include_str!("silica/system/manager.idl"),
    ),
    (
        "silica/system/pressure.idl",
        include_str!("silica/system/pressure.idl"),
    ),
    (
        "silica/system/slots.idl",
        include_str!("silica/system/slots.idl"),
    ),
    (
        "silica/tpm/device.idl",
        include_str!("silica/tpm/device.idl"),
    ),
    ("silica/ui/a11y.idl", include_str!("silica/ui/a11y.idl")),
    (
        "silica/ui/compositor.idl",
        include_str!("silica/ui/compositor.idl"),
    ),
    (
        "silica/ui/notifications.idl",
        include_str!("silica/ui/notifications.idl"),
    ),
    (
        "silica/ui/screencast.idl",
        include_str!("silica/ui/screencast.idl"),
    ),
    (
        "silica/ui/surface.idl",
        include_str!("silica/ui/surface.idl"),
    ),
    (
        "silica/watchdog/device.idl",
        include_str!("silica/watchdog/device.idl"),
    ),
];

/// The interfaces in the files `names`.
///
/// # Panics
/// If there is no such file.
pub fn sources(names: &[&str]) -> Vec<(&'static str, &'static str)> {
    let source = |name: &&str| {
        *ALL.iter()
            .find(|(file, _)| file == name)
            .unwrap_or_else(|| panic!("no interface {name}"))
    };
    names.iter().map(source).collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    fn files(dir: &Path, under: &str, all: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let name = format!("{under}{}", entry.file_name().to_str().unwrap());
            if entry.file_type().unwrap().is_dir() {
                files(&entry.path(), &format!("{name}/"), all);
            } else if name.ends_with(".idl") {
                all.push(name);
            }
        }
    }

    #[test]
    fn every_file_is_listed() {
        let mut there = Vec::new();
        files(Path::new(env!("CARGO_MANIFEST_DIR")), "", &mut there);
        there.sort();
        assert_eq!(
            super::ALL.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
            there
        );
    }

    #[test]
    fn they_compile_together() {
        let all: Vec<_> = super::ALL
            .iter()
            .map(|(name, text)| (name.into(), text.to_string()))
            .collect();
        idlc::compile(&all).unwrap();
    }
}
