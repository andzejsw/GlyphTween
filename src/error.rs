use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Error {
    #[serde(skip)]
    pub exit: u8,
    pub code: &'static str,
    pub hint: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<u32>,
}

impl Error {
    #[cold]
    #[inline(never)]
    pub fn invalid(code: &'static str, hint: impl Into<String>) -> Self {
        Self {
            exit: 2,
            code,
            hint: hint.into(),
            side: None,
            path: None,
            command: None,
            from: None,
            to: None,
        }
    }

    #[cold]
    #[inline(never)]
    pub fn unsupported(code: &'static str, hint: impl Into<String>) -> Self {
        Self {
            exit: 3,
            ..Self::invalid(code, hint)
        }
    }

    #[cold]
    #[inline(never)]
    pub fn file(path: &std::path::Path, err: std::io::Error) -> Self {
        let (code, detail) = if err.kind() == std::io::ErrorKind::AlreadyExists {
            (
                "OUTPUT_EXISTS",
                "File exists. Use --force to replace it.".to_owned(),
            )
        } else {
            ("FILE_ERROR", err.to_string())
        };
        Self {
            exit: 4,
            ..Self::invalid(code, format!("{}: {detail}", path.display()))
        }
    }

    pub fn at_path(mut self, index: usize) -> Self {
        self.path = Some(index);
        self
    }

    pub fn at_command(mut self, index: usize) -> Self {
        self.command = Some(index);
        self
    }

    pub fn counts(mut self, from: usize, to: usize) -> Self {
        self.from = from.try_into().ok();
        self.to = to.try_into().ok();
        self
    }

    pub fn side(mut self, side: &'static str) -> Self {
        self.side = Some(side);
        self
    }
}

impl From<lexopt::Error> for Error {
    fn from(err: lexopt::Error) -> Self {
        Self::invalid("USAGE", err.to_string())
    }
}
