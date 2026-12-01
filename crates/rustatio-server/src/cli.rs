#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Run,
    Version,
    Help,
}

pub fn action<I>(args: I) -> Action
where
    I: IntoIterator<Item = String>,
{
    for arg in args {
        match arg.as_str() {
            "-V" | "--version" => return Action::Version,
            "-h" | "--help" => return Action::Help,
            _ => {}
        }
    }

    Action::Run
}

#[cfg(test)]
mod tests {
    use super::{action, Action};

    #[test]
    fn detects_version_flags() {
        for flag in ["-V", "--version"] {
            assert_eq!(action([flag.to_string()]), Action::Version);
        }
    }

    #[test]
    fn detects_help_flags() {
        for flag in ["-h", "--help"] {
            assert_eq!(action([flag.to_string()]), Action::Help);
        }
    }

    #[test]
    fn defaults_to_run() {
        assert_eq!(action(std::iter::empty()), Action::Run);
        assert_eq!(action(["--unknown".to_string()]), Action::Run);
    }
}
