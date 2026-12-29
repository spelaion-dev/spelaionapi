//! A body written to a file that the person chose.

use std::fs::File;
use std::io::{self, Write};
use std::path::Path;

use super::{BLOCK, Body};

/// Makes a file at `path` with what `write` puts in it. What was there is replaced only once all
/// of it is written.
pub(crate) fn write_new(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    let folder = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty());
    let mut builder = tempfile::Builder::new();
    builder.prefix(".spelaionapi-");
    // As any other new file: a temporary one is only for who makes it.
    #[cfg(unix)]
    builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
    let mut file = builder.tempfile_in(folder.unwrap_or(Path::new(".")))?;
    write(file.as_file_mut())?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

impl Body {
    /// Writes it whole to `path`, as it came and out of its encoding.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        write_new(path, |file| {
            let mut at = 0;
            while at < self.len() {
                let block = self.bytes(at, BLOCK)?;
                at += block.len() as u64;
                file.write_all(&block)?;
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::every_way;

    #[test]
    fn a_body_is_saved_byte_by_byte_over_what_was_there() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("answer.bin");
        let content: Vec<u8> = (0..200_000_u32).flat_map(u32::to_le_bytes).collect();
        for body in every_way(&content[..5000]) {
            body.save(&path).unwrap();
            assert_eq!(std::fs::read(&path).unwrap(), content[..5000]);
        }
        let mut writer = super::super::Writer::with(folder.path(), 0);
        writer.write(&content).unwrap();
        let body = writer.finish();
        body.save(&path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), content);
        every_way(b"")[0].save(&path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"");
    }

    #[test]
    fn one_that_cannot_be_saved_leaves_what_was_there() {
        let folder = tempfile::tempdir().unwrap();
        let taken = folder.path().join("a folder");
        std::fs::create_dir(&taken).unwrap();
        let body = every_way(b"new").remove(0);
        assert!(body.save(&taken).is_err());
        assert!(body.save(&folder.path().join("none/answer.txt")).is_err());
        let left: Vec<_> = std::fs::read_dir(folder.path()).unwrap().collect();
        assert_eq!(left.len(), 1, "only the folder");
    }

    #[cfg(unix)]
    #[test]
    fn a_saved_body_can_be_read_as_any_other_file() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let mode = |name: &str| {
            let meta = std::fs::metadata(folder.path().join(name)).unwrap();
            meta.permissions().mode() & 0o777
        };
        every_way(b"a")[0]
            .save(&folder.path().join("ours"))
            .unwrap();
        std::fs::write(folder.path().join("usual"), "a").unwrap();
        assert_eq!(mode("ours"), mode("usual"));
    }
}
