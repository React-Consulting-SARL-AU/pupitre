use agent_client::CallError;

/// What a screen holds of a reading: never a bare `Option`, so a refusal is never mistaken for "nothing yet".
pub enum Load<T> {
    Loading,
    Ready(T),
    Refused(CallError),
}

impl<T> Load<T> {
    pub fn from_answer(answer: Result<T, CallError>) -> Self {
        match answer {
            Ok(value) => Self::Ready(value),
            Err(error) => Self::Refused(error),
        }
    }

    pub fn ready(&self) -> Option<&T> {
        match self {
            Self::Ready(value) => Some(value),
            Self::Loading | Self::Refused(_) => None,
        }
    }

    pub fn refusal(&self) -> Option<&CallError> {
        match self {
            Self::Refused(error) => Some(error),
            Self::Loading | Self::Ready(_) => None,
        }
    }

    #[cfg(test)]
    pub fn is_loading(&self) -> bool {
        matches!(self, Self::Loading)
    }
}

#[cfg(test)]
mod tests {
    use agent_client::Refusal;

    use super::*;

    #[test]
    fn an_answer_lands_in_its_state() {
        assert_eq!(Load::from_answer(Ok::<u8, CallError>(3)).ready(), Some(&3));
        assert!(
            Load::<u8>::from_answer(Err(CallError::Refused(Refusal::Closed)))
                .refusal()
                .is_some()
        );
        assert!(Load::<u8>::Loading.is_loading());
    }
}
