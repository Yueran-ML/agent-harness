//! What a counting test of the benchmarks holds its numbers to: every number is measured and
//! written down first, and only then are those that are over their bound refused, all at once,
//! so that one run of a test says every number that is to be put right.

use std::fmt::Write as _;

/// The numbers of one test, each with the most that it may be.
#[derive(Debug)]
pub struct Bounds {
    name: String,
    rows: Vec<(String, u64, u64)>,
}

impl Bounds {
    /// The numbers of the test `name`, none yet.
    #[must_use]
    pub fn of(name: impl Into<String>) -> Bounds {
        Bounds {
            name: name.into(),
            rows: vec![],
        }
    }

    /// Write down that `what` was measured as `measured`, and may be `most` at most.
    pub fn hold(&mut self, what: impl Into<String>, measured: u64, most: u64) {
        self.rows.push((what.into(), measured, most));
    }

    /// The numbers as one line of JSON: `{"test": name, "measured": {what: number, ...}}`, in
    /// the order in which they were written down.
    #[must_use]
    pub fn line(&self) -> String {
        let mut line = format!("{{\"test\":{:?},\"measured\":{{", self.name);
        for (at, (what, measured, _)) in self.rows.iter().enumerate() {
            let comma = if at == 0 { "" } else { "," };
            let _ = write!(line, "{comma}{what:?}:{measured}");
        }
        line.push_str("}}");
        line
    }

    /// The numbers that are over their bound, each as a line that says both.
    #[must_use]
    pub fn over(&self) -> Vec<String> {
        self.rows
            .iter()
            .filter(|(_, measured, most)| measured > most)
            .map(|(what, measured, most)| format!("{what}: {measured}, and at most {most}"))
            .collect()
    }

    /// Print the numbers on stderr as one line of JSON, and then refuse those over their bound.
    ///
    /// # Panics
    /// A number is over its bound: the panic names every one that is, with what was measured.
    pub fn finish(self) {
        eprintln!("{}", self.line());
        let over = self.over();
        let count = over.len();
        assert!(
            count == 0,
            "{} is over what it is held to:\n  {}",
            self.name,
            over.join("\n  ")
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_number_is_written_and_only_those_over_their_bound_are_refused() {
        let mut bounds = Bounds::of("a test");
        bounds.hold("copies", 3, 4);
        bounds.hold("bytes", 10, 10);
        bounds.hold("looks", 7, 6);
        assert_eq!(
            bounds.line(),
            r#"{"test":"a test","measured":{"copies":3,"bytes":10,"looks":7}}"#
        );
        assert_eq!(bounds.over(), ["looks: 7, and at most 6"]);
    }
}
