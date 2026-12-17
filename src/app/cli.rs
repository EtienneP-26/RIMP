//! Command line options.

/// Canvas size used when none is given, in pixels.
pub const DEFAULT_SIZE: (usize, usize) = (4000, 3000);

/// Largest canvas side: the GPU's default texture size limit.
const MAX_SIDE: usize = 8192;

/// How to call the program.
const USAGE: &str = "usage: rimp [--size WIDTH HEIGHT]";

/// Reads the canvas size from the arguments (program name excluded).
pub fn parse_size(args: &[String]) -> Result<(usize, usize), String> {
    match args {
        [] => Ok(DEFAULT_SIZE),
        [flag, width, height] if flag == "--size" => Ok((parse_side(width)?, parse_side(height)?)),
        _ => Err(USAGE.to_string()),
    }
}

/// Parses one side of the canvas, between 1 and `MAX_SIDE` pixels.
fn parse_side(text: &str) -> Result<usize, String> {
    match text.parse::<usize>() {
        Ok(side) if (1..=MAX_SIDE).contains(&side) => Ok(side),
        _ => Err(format!(
            "invalid size \"{text}\": expected a whole number from 1 to {MAX_SIDE}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Turns string literals into owned arguments.
    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    /// No argument gives the default size.
    #[test]
    fn no_argument_gives_default() {
        assert_eq!(parse_size(&[]), Ok(DEFAULT_SIZE));
    }

    /// `--size W H` gives that size.
    #[test]
    fn size_flag_is_read() {
        assert_eq!(
            parse_size(&args(&["--size", "1920", "1080"])),
            Ok((1920, 1080))
        );
    }

    /// The limits 1 and `MAX_SIDE` are accepted.
    #[test]
    fn limits_are_accepted() {
        assert_eq!(parse_size(&args(&["--size", "1", "8192"])), Ok((1, 8192)));
    }

    /// Zero, too big, negative or non-numeric sides are refused.
    #[test]
    fn bad_sides_are_refused() {
        for bad in ["0", "8193", "-5", "abc", "12.5", ""] {
            assert!(parse_size(&args(&["--size", bad, "100"])).is_err(), "{bad}");
            assert!(parse_size(&args(&["--size", "100", bad])).is_err(), "{bad}");
        }
    }

    /// A missing value, an extra value or an unknown flag shows the usage.
    #[test]
    fn wrong_shape_shows_usage() {
        for list in [
            &["--size"][..],
            &["--size", "100"],
            &["--size", "1", "2", "3"],
            &["--width", "1", "2"],
        ] {
            assert_eq!(parse_size(&args(list)), Err(USAGE.to_string()));
        }
    }
}
