//! Numeric controls for a reactive Typst drawing. No new interpreter or I/O.
#[derive(Clone, Debug)]
pub(crate) struct Slider {
    pub name: String,
    pub min: f64,
    pub max: f64,
    pub initial: f64,
    pub step: f64,
}

#[derive(Debug)]
pub(crate) struct Block<'a> {
    pub sliders: Vec<Slider>,
    body: &'a str,
}

impl<'a> Block<'a> {
    /// Header: // slider name min max initial step
    /// The rest of the block is an ordinary Typst document.
    pub fn parse(source: &'a str) -> Result<Self, String> {
        if source.len() > 10 * 1024 || source.lines().count() > 480 {
            return Err("Interactive drawing source limit exceeded".into());
        }
        let mut sliders = Vec::new();
        let mut body = source;
        while let Some(line) = body.lines().next() {
            let trimmed = line.trim();
            let tail = trimmed
                .strip_prefix("// slider")
                .filter(|tail| tail.is_empty() || tail.starts_with(char::is_whitespace));
            let Some(tail) = tail else { break };
            let fields: Vec<_> = tail.split_whitespace().collect();
            if fields.len() != 5 {
                return Err("Expected: // slider name min max initial step".into());
            }
            let name = fields[0];
            if name.len() > 32
                || !name.starts_with(|c: char| c.is_ascii_alphabetic())
                || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                || sliders.iter().any(|s: &Slider| s.name == name)
            {
                return Err(format!("Invalid or duplicate slider name: {name}"));
            }
            if sliders.len() >= 8 {
                return Err("At most eight sliders per drawing".into());
            }
            let number = |s: &str| {
                s.parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite() && v.abs() <= 1e9)
                    .ok_or_else(|| format!("Invalid slider number: {s}"))
            };
            let (min, max, initial, step) = (
                number(fields[1])?,
                number(fields[2])?,
                number(fields[3])?,
                number(fields[4])?,
            );
            if min >= max
                || !(min..=max).contains(&initial)
                || step <= 0.
                || step > max - min
                || (max - min) / step > 10_000.
            {
                return Err(format!("Invalid slider range or step: {name}"));
            }
            sliders.push(Slider {
                name: name.to_owned(),
                min,
                max,
                initial,
                step,
            });
            body = body.split_once('\n').map_or("", |(_, rest)| rest);
        }
        if sliders.is_empty() || body.trim().is_empty() {
            return Err("Interactive drawing needs a slider header and Typst body".into());
        }
        Ok(Self { sliders, body })
    }

    pub fn defaults(&self) -> Vec<f64> {
        self.sliders.iter().map(|s| s.initial).collect()
    }

    /// Generate declarations from validated identifiers and numeric values only.
    pub fn typst_source(&self, values: &[f64]) -> Result<String, String> {
        use std::fmt::Write;
        if values.len() != self.sliders.len() {
            return Err("Incorrect number of slider values".into());
        }
        let mut source = String::new();
        for (slider, &value) in self.sliders.iter().zip(values) {
            if !value.is_finite() || !(slider.min..=slider.max).contains(&value) {
                return Err(format!("Slider value out of range: {}", slider.name));
            }
            // Debug formatting preserves the float type even for whole numbers.
            writeln!(source, "#let {} = {value:?}", slider.name).unwrap();
        }
        source.push_str(self.body);
        Ok(source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = "// slider a 0.25 4 2.25 0.25\n// slider b 0.25 4 2 0.25\nArea: #(a*b)";

    #[test]
    fn values_bind_without_changing_the_document() {
        let block = Block::parse(EXAMPLE).unwrap();
        assert_eq!(block.defaults(), vec![2.25, 2.]);
        assert_eq!(
            block.typst_source(&[3., 1.5]).unwrap(),
            "#let a = 3.0\n#let b = 1.5\nArea: #(a*b)"
        );
        assert!(block.typst_source(&[3.]).is_err());
        assert!(block.typst_source(&[f64::NAN, 2.]).is_err());
        assert!(block.typst_source(&[5., 2.]).is_err());
    }

    #[test]
    fn rejects_invalid_headers() {
        for header in [
            "// slider x 0 1 2 0.1",
            "// slider x 1 0 0 0.1",
            "// slider x 0 1 0 0",
            "// slider x 0 1 0 0.0000001",
            "// slider x 0 inf 1 1",
            "// slider x; 0 1 0 1",
            "// slider x 0 1 0 1\n// slider x 0 1 0 1",
            "// slider x 0 1 0",
        ] {
            assert!(Block::parse(&format!("{header}\n#x")).is_err(), "{header}");
        }
        assert!(Block::parse("Just Typst").is_err());
        assert!(Block::parse("// slider x 0 1 0 1").is_err());
    }

    #[test]
    fn crlf_headers_preserve_body() {
        let block = Block::parse("// slider x 0 1 0 0.1\r\n#x\r\n").unwrap();
        assert_eq!(block.typst_source(&[0.5]).unwrap(), "#let x = 0.5\n#x\r\n");
    }
}
