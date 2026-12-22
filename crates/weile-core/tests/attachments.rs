//! Anhänge (F23): Ablage, Doppeltes, Suche nach Dateinamen, Aufräumen, Backups.

use std::path::PathBuf;

use serde_json::json;
use weile_core::attachments;
use weile_core::backup::{self, Reason};
use weile_core::*;

const TZ: &str = "Europe/Berlin";
const T0: i64 = 1_765_627_501_000;

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn tmp(name: &str) -> Dir {
    let d = std::env::temp_dir().join(format!(
        "weile-att-{name}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

fn store(d: &Dir) -> Store {
    Store::open(&d.0.join("c.db"))
        .unwrap()
        .with_attachments_dir(d.0.join("attachments"))
}

fn file_block(id: &str, url: &str, name: &str) -> Block {
    Block {
        id: id.into(),
        kind: "file".into(),
        props: json!({"url": url, "name": name, "caption": ""}),
        content: None,
        children: vec![],
    }
}

#[test]
fn stores_once_per_content_and_keeps_the_first_name() {
    let d = tmp("dedupe");
    let mut s = store(&d);
    let a = s
        .add_attachment("Rechnung.PDF", "", b"%PDF-1.4 x", T0)
        .unwrap();
    assert_eq!(a.attachment.mime, "application/pdf");
    assert_eq!(a.url, format!("attachment:{}", a.attachment.hash));
    let (_, path) = s.attachment_path(&a.attachment.hash).unwrap();
    assert!(path.ends_with(format!(
        "{}/{}.pdf",
        &a.attachment.hash[..2],
        a.attachment.hash
    )));
    assert_eq!(std::fs::read(&path).unwrap(), b"%PDF-1.4 x");

    let b = s
        .add_attachment("kopie.pdf", "application/pdf", b"%PDF-1.4 x", T0 + 1)
        .unwrap();
    assert_eq!(b.attachment, a.attachment);
    assert!(s.attachment("nicht-da").is_err());
    assert!(s.attachment_path(&"0".repeat(64)).is_err());
}

#[test]
fn without_folder_no_attachments() {
    let mut s = Store::open_in_memory().unwrap();
    assert!(s.add_attachment("a.txt", "text/plain", b"x", T0).is_err());
}

#[test]
fn file_names_are_searchable() {
    let d = tmp("search");
    let mut s = store(&d);
    let a = s
        .add_attachment("Urlaubsplan.xlsx", "", b"zip", T0)
        .unwrap();
    let id = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&id, &[file_block("f", &a.url, "Urlaubsplan.xlsx")], T0)
        .unwrap();
    assert_eq!(s.search("urlaubsplan", 10).unwrap().len(), 1);
    assert!(s
        .get_meta(&id)
        .unwrap()
        .snippet
        .contains("Urlaubsplan.xlsx"));
}

#[test]
fn purge_removes_files_nothing_refers_to() {
    let d = tmp("gc");
    let mut s = store(&d);
    let keep = s.add_attachment("bleibt.txt", "", b"bleibt", T0).unwrap();
    let gone = s.add_attachment("weg.txt", "", b"weg", T0).unwrap();
    let id = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&id, &[file_block("f", &gone.url, "weg.txt")], T0)
        .unwrap();
    // Aus dem Dokument entfernt, aber in einer früheren Fassung: bleibt.
    s.save_document(&id, &[], T0 + 60_000).unwrap();
    let other = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&other, &[file_block("k", &keep.url, "bleibt.txt")], T0)
        .unwrap();
    assert!(s.gc_attachments().unwrap().is_empty());

    s.trash(&id, T0).unwrap();
    s.purge(&id, T0).unwrap();
    assert!(s.attachment(&gone.attachment.hash).is_err());
    assert!(!d
        .0
        .join("attachments")
        .join(&gone.attachment.hash[..2])
        .join(format!("{}.txt", gone.attachment.hash))
        .exists());
    assert!(s.attachment_path(&keep.attachment.hash).is_ok());
}

#[test]
fn backups_carry_the_files_and_restore_brings_them_back() {
    let d = tmp("backup");
    let bdir = d.0.join("backups");
    let mut s = store(&d);
    let a = s
        .add_attachment("foto.jpg", "image/jpeg", b"jpegdaten", T0)
        .unwrap();
    let id = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&id, &[file_block("f", &a.url, "foto.jpg")], T0)
        .unwrap();
    let b = s.backup_now(&bdir, Reason::Manual, T0).unwrap();
    let mirrored = bdir
        .join("attachments")
        .join(&a.attachment.hash[..2])
        .join(format!("{}.jpg", a.attachment.hash));
    assert_eq!(std::fs::read(&mirrored).unwrap(), b"jpegdaten");

    // Dokument endgültig gelöscht → Datei weg; Backup zurückspielen → Datei wieder da.
    s.trash(&id, T0).unwrap();
    s.purge(&id, T0).unwrap();
    assert!(s.attachment_path(&a.attachment.hash).is_err());
    s.restore_backup(&bdir, &d.0.join("cfg"), &b.file_name, T0 + 1000)
        .unwrap();
    let (_, path) = s.attachment_path(&a.attachment.hash).unwrap();
    assert_eq!(std::fs::read(path).unwrap(), b"jpegdaten");
    assert!(backup::list(&bdir).unwrap().len() >= 2);
}

#[test]
fn exif_date_from_a_real_jpeg() {
    // Kleinste JPEG-Datei mit EXIF: SOI, APP1 (Exif, TIFF little endian, IFD0 → ExifIFD mit
    // DateTimeOriginal und OffsetTimeOriginal), EOI.
    let jpeg = jpeg_with_exif("2024:07:14 18:22:05", "+02:00");
    assert_eq!(
        attachments::exif_taken_at(&jpeg).as_deref(),
        Some("2024-07-14T18:22:05+02:00")
    );
}

fn jpeg_with_exif(date: &str, offset: &str) -> Vec<u8> {
    let mut date = date.as_bytes().to_vec();
    date.push(0); // 20 Bytes
    let mut off = offset.as_bytes().to_vec();
    off.push(0); // 7 Bytes
                 // TIFF: Header(8) + IFD0(2+12+4=18) → ExifIFD bei 26: (2+2*12+4=30) → Daten ab 56.
    let mut t = Vec::new();
    t.extend_from_slice(b"II*\0");
    t.extend_from_slice(&8u32.to_le_bytes());
    // IFD0: 1 Eintrag ExifIFDPointer (0x8769, LONG, 1, 26)
    t.extend_from_slice(&1u16.to_le_bytes());
    t.extend_from_slice(&0x8769u16.to_le_bytes());
    t.extend_from_slice(&4u16.to_le_bytes());
    t.extend_from_slice(&1u32.to_le_bytes());
    t.extend_from_slice(&26u32.to_le_bytes());
    t.extend_from_slice(&0u32.to_le_bytes());
    // ExifIFD: DateTimeOriginal (0x9003, ASCII, 20, @56), OffsetTimeOriginal (0x9011, ASCII, 7, @76)
    t.extend_from_slice(&2u16.to_le_bytes());
    t.extend_from_slice(&0x9003u16.to_le_bytes());
    t.extend_from_slice(&2u16.to_le_bytes());
    t.extend_from_slice(&20u32.to_le_bytes());
    t.extend_from_slice(&56u32.to_le_bytes());
    t.extend_from_slice(&0x9011u16.to_le_bytes());
    t.extend_from_slice(&2u16.to_le_bytes());
    t.extend_from_slice(&7u32.to_le_bytes());
    t.extend_from_slice(&76u32.to_le_bytes());
    t.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(t.len(), 56);
    t.extend_from_slice(&date);
    t.extend_from_slice(&off);
    let mut app1 = b"Exif\0\0".to_vec();
    app1.extend_from_slice(&t);
    let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1];
    out.extend_from_slice(&((app1.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(&app1);
    out.extend_from_slice(&[0xFF, 0xD9]);
    out
}

#[test]
fn export_copies_referenced_files_and_links_them_in_markdown() {
    use weile_core::export::write_export;
    let d = tmp("export");
    let mut s = store(&d);
    let a = s
        .add_attachment("foto.jpg", "image/jpeg", b"jpegdaten", T0)
        .unwrap();
    let old = s
        .add_attachment("alt.txt", "text/plain", b"frueher", T0)
        .unwrap();
    let hidden = s
        .add_attachment("geheim.pdf", "", b"%PDF-1.4 g", T0)
        .unwrap();
    let id = s.create_document(T0, TZ, None).unwrap().id;
    // Frühere Fassung verweist auf `alt.txt`, die aktuelle nur noch auf das Foto.
    s.save_document(&id, &[file_block("f", &old.url, "alt.txt")], T0)
        .unwrap();
    s.save_document(&id, &[file_block("f", &a.url, "foto.jpg")], T0 + 3_600_000)
        .unwrap();
    // Anhang nur in einem Dokument im Papierkorb: gehört nicht in den Export.
    let gone = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&gone, &[file_block("g", &hidden.url, "geheim.pdf")], T0)
        .unwrap();
    s.trash(&gone, T0).unwrap();

    let files = vec![ExportFile {
        id: id.clone(),
        name: "notiz".into(),
        markdown: format!("![foto.jpg]({})\n", a.url),
    }];
    let dir = write_export(&s, &d.0.join("out"), "export", &files, None).unwrap();
    let adir = dir.join("anhaenge");
    let foto = format!("{}.jpg", a.attachment.hash);
    assert_eq!(std::fs::read(adir.join(&foto)).unwrap(), b"jpegdaten");
    assert_eq!(
        std::fs::read(adir.join(format!("{}.txt", old.attachment.hash))).unwrap(),
        b"frueher"
    );
    assert!(!adir
        .join(format!("{}.pdf", hidden.attachment.hash))
        .exists());
    assert_eq!(std::fs::read_dir(&adir).unwrap().count(), 2);
    let md = std::fs::read_to_string(dir.join("markdown").join("notiz.md")).unwrap();
    assert_eq!(md, format!("![foto.jpg](../anhaenge/{foto})\n"));
}

#[test]
fn export_without_attachments_has_no_folder() {
    use weile_core::export::write_export;
    let d = tmp("export-none");
    let mut s = store(&d);
    let id = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&id, &[file_block("f", "https://example.org/x", "x")], T0)
        .unwrap();
    let dir = write_export(&s, &d.0.join("out"), "export", &[], None).unwrap();
    assert!(!dir.join("anhaenge").exists());
}
