//! A large text file read as it arrives, keeping only the lines asked for
//! (the ČSÚ CPI file: ~70 MB of which a few hundred rows are wanted).

use super::{Conditional, FetchError, Fetcher, Headers, MIB, Target};

/// Decompressed bytes one streamed file may have.
pub const STREAM_MAX_BYTES: usize = 256 * MIB;
/// The longest line.
const LINE_MAX_BYTES: usize = MIB;

/// Collects the first line and the lines containing every needle; the kept
/// text is capped at the target's body cap.
struct Keep<'a> {
    needles: &'a [String],
    cap: usize,
    kept: Vec<String>,
    size: usize,
}

impl Keep<'_> {
    fn line(&mut self, raw: &[u8]) -> Result<(), FetchError> {
        let line = String::from_utf8_lossy(raw);
        let line = line.trim_end_matches('\r');
        let wanted = self.kept.is_empty() || self.needles.iter().all(|n| line.contains(n.as_str()));
        if wanted {
            self.size += line.len();
            if self.size > self.cap {
                return Err(FetchError::TooLarge(self.cap));
            }
            self.kept.push(line.to_string());
        }
        Ok(())
    }
}

impl Fetcher {
    /// `GET url` ([`Target::Bulk`]: egress rule, its total time, at most
    /// [`Timeouts::series`] between two chunks) streamed line by line: the
    /// first line, then those containing every one of `needles`. At most
    /// [`STREAM_MAX_BYTES`] read, the kept lines within the target's cap.
    ///
    /// [`Timeouts::series`]: super::Timeouts::series
    pub async fn get_lines(
        &self,
        url: &str,
        needles: &[String],
    ) -> Result<Vec<String>, FetchError> {
        let target = Target::Bulk;
        let idle = self.timeouts.series;
        let Some(mut res) = self
            .send(url, target, Conditional::default(), Headers::default())
            .await?
        else {
            return Err(FetchError::Status(304));
        };
        let mut keep = Keep {
            needles,
            cap: target.max_bytes(),
            kept: Vec::new(),
            size: 0,
        };
        let (mut partial, mut read) = (Vec::new(), 0usize);
        loop {
            let next = tokio::time::timeout(idle, res.chunk())
                .await
                .map_err(|_| FetchError::Timeout)?;
            let Some(chunk) = next.map_err(|e| FetchError::classify(&e))? else {
                break;
            };
            read += chunk.len();
            if read > STREAM_MAX_BYTES {
                return Err(FetchError::TooLarge(STREAM_MAX_BYTES));
            }
            partial.extend_from_slice(&chunk);
            let mut start = 0;
            while let Some(n) = partial[start..].iter().position(|b| *b == b'\n') {
                keep.line(&partial[start..start + n])?;
                start += n + 1;
            }
            partial.drain(..start);
            if partial.len() > LINE_MAX_BYTES {
                return Err(FetchError::TooLarge(LINE_MAX_BYTES));
            }
        }
        if !partial.is_empty() {
            keep.line(&partial)?;
        }
        Ok(keep.kept)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_header_and_matching_lines() {
        let needles = vec!["CZ".to_string(), "IZ".to_string()];
        let mut k = Keep {
            needles: &needles,
            cap: 100,
            kept: Vec::new(),
            size: 0,
        };
        for l in ["head\r", "CZ IZ 1", "CZ only", "IZ CZ 2\r"] {
            k.line(l.as_bytes()).expect("line");
        }
        assert_eq!(k.kept, ["head", "CZ IZ 1", "IZ CZ 2"]);
        k.cap = 10;
        assert_eq!(k.line(b"CZ IZ long"), Err(FetchError::TooLarge(10)));
    }
}
