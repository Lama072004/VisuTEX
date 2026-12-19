//! Zeilenrahmen (NDJSON): eine JSON-Nachricht je Zeile, UTF-8, Trenner `\n` (ein `\r` davor wird
//! entfernt), ein BOM am Strombeginn wird übergangen. Zeilen über der Höchstlänge werden bis zum
//! nächsten Zeilenende verworfen und als [`Line::TooLong`] gemeldet – der Puffer wächst nie über die
//! Grenze hinaus.

use std::io::{self, BufRead, BufReader, Read, Write};

/// Höchstlänge einer Zeile wie im Host (32 MB).
pub const MAX_LINE_BYTES: usize = 32 * 1024 * 1024;

/// Ergebnis eines Lesevorgangs.
#[derive(Debug, PartialEq, Eq)]
pub enum Line {
    /// Eine vollständige Zeile ohne Zeilenende (kann leer sein).
    Text(String),
    /// Die Zeile war länger als erlaubt und wurde verworfen.
    TooLong,
    /// Die Zeile war kein gültiges UTF-8 und wurde verworfen.
    InvalidUtf8,
}

/// Liest Zeilen mit Längengrenze aus einem Datenstrom.
pub struct LineReader<R: Read> {
    inner: BufReader<R>,
    max: usize,
    first: bool,
}

impl<R: Read> LineReader<R> {
    pub fn new(reader: R, max: usize) -> Self {
        Self {
            inner: BufReader::with_capacity(64 * 1024, reader),
            max,
            first: true,
        }
    }

    /// Nächste Zeile; `Ok(None)` am Ende des Stroms.
    pub fn next_line(&mut self) -> io::Result<Option<Line>> {
        let mut buffer: Vec<u8> = Vec::new();
        let mut too_long = false;
        let mut saw_anything = false;
        loop {
            let available = match self.inner.fill_buf() {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            if available.is_empty() {
                if !saw_anything {
                    return Ok(None);
                }
                break;
            }
            saw_anything = true;
            match available.iter().position(|byte| *byte == b'\n') {
                Some(position) => {
                    if !too_long {
                        let part = available.get(..position).unwrap_or_default();
                        if buffer.len().saturating_add(part.len()) > self.max {
                            too_long = true;
                            buffer = Vec::new();
                        } else {
                            buffer.extend_from_slice(part);
                        }
                    }
                    self.inner.consume(position.saturating_add(1));
                    break;
                }
                None => {
                    let length = available.len();
                    if !too_long {
                        if buffer.len().saturating_add(length) > self.max {
                            too_long = true;
                            buffer = Vec::new();
                        } else {
                            buffer.extend_from_slice(available);
                        }
                    }
                    self.inner.consume(length);
                }
            }
        }
        let first = std::mem::replace(&mut self.first, false);
        if too_long {
            return Ok(Some(Line::TooLong));
        }
        if buffer.last() == Some(&b'\r') {
            buffer.pop();
        }
        if first && buffer.starts_with(&[0xEF, 0xBB, 0xBF]) {
            buffer.drain(..3);
        }
        Ok(Some(match String::from_utf8(buffer) {
            Ok(text) => Line::Text(text),
            Err(_) => Line::InvalidUtf8,
        }))
    }
}

/// Schreibt eine Nachricht als eine Zeile (kompaktes JSON + `\n`) und leert den Puffer.
pub fn write_line(writer: &mut dyn Write, message: &serde_json::Value) -> io::Result<()> {
    let mut text = serde_json::to_string(message).map_err(io::Error::other)?;
    text.push('\n');
    writer.write_all(text.as_bytes())?;
    writer.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(input: &[u8], max: usize) -> Vec<Line> {
        let mut reader = LineReader::new(input, max);
        let mut out = Vec::new();
        while let Some(line) = reader.next_line().unwrap() {
            out.push(line);
        }
        out
    }

    #[test]
    fn liest_zeilen_mit_bom_crlf_und_ohne_letztes_zeilenende() {
        let input = b"\xEF\xBB\xBF{\"a\":1}\r\n\n{\"b\":2}";
        assert_eq!(
            lines(input, 100),
            vec![
                Line::Text("{\"a\":1}".into()),
                Line::Text(String::new()),
                Line::Text("{\"b\":2}".into())
            ]
        );
    }

    #[test]
    fn zu_lange_zeile_wird_verworfen_und_naechste_gelesen() {
        let input = b"0123456789\nkurz\n";
        assert_eq!(
            lines(input, 5),
            vec![Line::TooLong, Line::Text("kurz".into())]
        );
        // genau an der Grenze ist erlaubt
        assert_eq!(lines(b"12345\n", 5), vec![Line::Text("12345".into())]);
    }

    #[test]
    fn ungueltiges_utf8_wird_gemeldet() {
        assert_eq!(
            lines(b"\xFF\xFE\nok\n", 100),
            vec![Line::InvalidUtf8, Line::Text("ok".into())]
        );
    }

    #[test]
    fn leerer_strom() {
        assert!(lines(b"", 10).is_empty());
    }
}
