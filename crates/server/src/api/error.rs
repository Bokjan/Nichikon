use std::time::Duration;

use axum::{
    Json,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Serialize;
use tracing::error;
use utoipa::ToSchema;

use super::attempts::TooMany;
use crate::{
    accounts::{CreateUserError, SiteError, UnfitPassword},
    invitations, resets,
};

/// What went wrong, for programs. The codes stay the same, so clients can rely on them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// The request cannot be read.
    InvalidRequest,
    /// Nobody is logged in, or the session has expired.
    Unauthenticated,
    /// There is no user with this name and password.
    InvalidCredentials,
    /// The present password, which is needed for this, is a different one. The session goes on.
    WrongPassword,
    /// A new password has too few characters.
    PasswordTooShort,
    /// A new password has too many characters.
    PasswordTooLong,
    /// A new password has fewer than 3 of upper case, lower case, digits and symbols.
    PasswordTooSimple,
    /// A new password has something else than ASCII letters, digits and symbols, such as a space.
    PasswordInvalidCharacters,
    /// The link does not exist, or has been used, replaced or withdrawn, or has expired.
    InvalidLink,
    /// The user may see the home, but only its owner can do this.
    NotOwner,
    /// Only an administrator can do this.
    NotAdmin,
    /// A user name is empty or too long, or has something else than ASCII letters, digits and `. _ @ + -`.
    InvalidUsername,
    /// Somebody has this user name.
    UsernameTaken,
    /// The user who is logged in has nothing to gain from the invitation: they can see the home, or it is
    /// only for an account. It has not been used up.
    AlreadyMember,
    /// Somebody else is logged in in this browser than the one who wanted to accept the invitation.
    OtherUser,
    /// There are as many invitations as are allowed. For a home, those who can see it count too.
    TooManyInvitations,
    /// The user, and those whom they have invited, have brought in as many new users lately as are allowed.
    /// Invitations that have not been used count too.
    TooManyNewUsers,
    /// Owners stay. Nobody could manage the home without them.
    OwnerCannotLeave,
    /// A name or a note is empty or too long, or has a line break or another character that is not for names.
    InvalidName,
    /// Not the IANA name of a time zone that the server knows.
    InvalidTimezone,
    /// Not 7 digits.
    InvalidPostalCode,
    /// The server does not know where this postal code is. It may be new, or there is none.
    UnknownPostalCode,
    /// The user already has a home with this name.
    NameTaken,
    /// The user has as many homes as are allowed.
    TooManySites,
    /// The home has as many credentials as are allowed. One has to be revoked first.
    TooManyCollectors,
    /// The device cannot be registered: no collector reports it any more, or that of the home is not the
    /// one that was to be replaced, or is still being read.
    DeviceChanged,
    /// The device belongs to another home. It is not said to which one.
    DeviceElsewhere,
    /// This server has no key for notifications, so it sends none.
    NotificationsNotSetUp,
    /// The browser says itself that it has no push service.
    NoPushService,
    /// The push service of the browser is not one of those that this server sends to.
    UnknownPushService,
    /// Notifications are not turned on in this browser, or not since the last login.
    NotSubscribed,
    /// The user has sent as many notifications for a test as are allowed for some time.
    TooManyTests,
    /// The user has set as many postal codes as are allowed for some time, for all homes together.
    TooManyPostalCodes,
    /// The request comes from a different web site.
    ForbiddenOrigin,
    NotFound,
    MethodNotAllowed,
    RequestTooLarge,
    /// The body is not `application/json`.
    UnsupportedMediaType,
    /// Too many wrong passwords for this user.
    TooManyAttempts,
    /// The user is already watching with as many connections as are allowed.
    TooManyStreams,
    /// A mistake in the server.
    Internal,
    /// The server is busy or has no database. Trying again later can help.
    Unavailable,
}

/// The body of every error.
#[derive(Serialize, ToSchema)]
pub struct ErrorBody {
    pub code: ErrorCode,
}

impl ErrorCode {
    fn status(self) -> StatusCode {
        match self {
            Self::InvalidRequest
            | Self::PasswordTooShort
            | Self::PasswordTooLong
            | Self::PasswordTooSimple
            | Self::PasswordInvalidCharacters
            | Self::InvalidName
            | Self::InvalidUsername
            | Self::NoPushService
            | Self::UnknownPushService
            | Self::InvalidPostalCode
            | Self::UnknownPostalCode
            | Self::InvalidTimezone => StatusCode::BAD_REQUEST,
            Self::Unauthenticated | Self::InvalidCredentials => StatusCode::UNAUTHORIZED,
            // Not 401, which says that nobody is logged in.
            Self::WrongPassword | Self::ForbiddenOrigin | Self::NotOwner | Self::NotAdmin => {
                StatusCode::FORBIDDEN
            }
            Self::NotFound | Self::InvalidLink => StatusCode::NOT_FOUND,
            Self::NameTaken
            | Self::TooManySites
            | Self::TooManyCollectors
            | Self::DeviceChanged
            | Self::DeviceElsewhere
            | Self::UsernameTaken
            | Self::AlreadyMember
            | Self::OtherUser
            | Self::TooManyInvitations
            | Self::TooManyNewUsers
            | Self::NotificationsNotSetUp
            | Self::NotSubscribed
            | Self::OwnerCannotLeave => StatusCode::CONFLICT,
            Self::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED,
            Self::RequestTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::UnsupportedMediaType => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Self::TooManyAttempts
            | Self::TooManyStreams
            | Self::TooManyTests
            | Self::TooManyPostalCodes => StatusCode::TOO_MANY_REQUESTS,
            Self::Internal => StatusCode::INTERNAL_SERVER_ERROR,
            Self::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
        }
    }

    /// The code for an error of axum, which only has a status.
    fn from_status(status: StatusCode) -> Self {
        match status {
            StatusCode::NOT_FOUND => Self::NotFound,
            StatusCode::METHOD_NOT_ALLOWED => Self::MethodNotAllowed,
            StatusCode::PAYLOAD_TOO_LARGE => Self::RequestTooLarge,
            StatusCode::UNSUPPORTED_MEDIA_TYPE => Self::UnsupportedMediaType,
            status if status.is_client_error() => Self::InvalidRequest,
            _ => Self::Internal,
        }
    }
}

impl IntoResponse for ErrorCode {
    fn into_response(self) -> Response {
        (self.status(), Json(ErrorBody { code: self })).into_response()
    }
}

/// Gives an error that axum has created the same form as all others. Its text is dropped, which can
/// quote the request, and with it a password.
pub fn with_code(response: Response) -> Response {
    let status = response.status();
    let json = HeaderValue::from_static("application/json");
    let is_error = status.is_client_error() || status.is_server_error();
    if !is_error || response.headers().get(header::CONTENT_TYPE) == Some(&json) {
        return response;
    }
    let mut replaced = ErrorCode::from_status(status).into_response();
    // Status 405 has to say which methods are allowed.
    if let Some(allow) = response.headers().get(header::ALLOW) {
        replaced.headers_mut().insert(header::ALLOW, allow.clone());
    }
    replaced
}

/// Why a handler does not give the answer that was asked for.
#[derive(Debug)]
pub struct ApiError {
    code: ErrorCode,
    retry_after: Option<Duration>,
}

impl ApiError {
    /// Too much of something other than wrong passwords.
    pub fn later(code: ErrorCode, TooMany(retry_after): TooMany) -> Self {
        Self {
            code,
            retry_after: Some(retry_after),
        }
    }
}

impl From<ErrorCode> for ApiError {
    fn from(code: ErrorCode) -> Self {
        Self {
            code,
            retry_after: None,
        }
    }
}

impl From<UnfitPassword> for ApiError {
    fn from(reason: UnfitPassword) -> Self {
        match reason {
            UnfitPassword::TooShort => ErrorCode::PasswordTooShort.into(),
            UnfitPassword::TooLong => ErrorCode::PasswordTooLong.into(),
            UnfitPassword::TooSimple => ErrorCode::PasswordTooSimple.into(),
            UnfitPassword::InvalidCharacters => ErrorCode::PasswordInvalidCharacters.into(),
        }
    }
}

impl From<SiteError> for ApiError {
    fn from(error: SiteError) -> Self {
        match error {
            SiteError::InvalidName => ErrorCode::InvalidName.into(),
            SiteError::InvalidTimezone => ErrorCode::InvalidTimezone.into(),
            SiteError::NameTaken => ErrorCode::NameTaken.into(),
            SiteError::TooManySites => ErrorCode::TooManySites.into(),
            SiteError::TooManyCollectors => ErrorCode::TooManyCollectors.into(),
            // Deleted since the access was checked.
            SiteError::UnknownUser(_) => ErrorCode::Unauthenticated.into(),
            SiteError::UnknownSite | SiteError::UnknownCollector | SiteError::UnknownDevice => {
                ErrorCode::NotFound.into()
            }
            SiteError::Database(error) => error.into(),
            SiteError::Token(error) => error.into(),
        }
    }
}

impl From<CreateUserError> for ApiError {
    fn from(error: CreateUserError) -> Self {
        match error {
            CreateUserError::InvalidName => ErrorCode::InvalidUsername.into(),
            CreateUserError::UnfitPassword(reason) => reason.into(),
            CreateUserError::NameTaken => ErrorCode::UsernameTaken.into(),
            CreateUserError::Database(error) => error.into(),
            CreateUserError::Hash(error) => error.into(),
        }
    }
}

impl From<invitations::IssueError> for ApiError {
    fn from(error: invitations::IssueError) -> Self {
        match error {
            invitations::IssueError::InvalidNote => ErrorCode::InvalidName.into(),
            invitations::IssueError::TooMany => ErrorCode::TooManyInvitations.into(),
            invitations::IssueError::TooManyNewUsers => ErrorCode::TooManyNewUsers.into(),
            // Deleted since the access was checked.
            invitations::IssueError::Gone => ErrorCode::NotFound.into(),
            invitations::IssueError::Database(error) => error.into(),
            invitations::IssueError::Token(error) => error.into(),
        }
    }
}

impl From<resets::IssueError> for ApiError {
    fn from(error: resets::IssueError) -> Self {
        match error {
            resets::IssueError::UnknownUser => ErrorCode::NotFound.into(),
            resets::IssueError::Database(error) => error.into(),
            resets::IssueError::Token(error) => error.into(),
        }
    }
}

impl From<TooMany> for ApiError {
    fn from(too_many: TooMany) -> Self {
        Self::later(ErrorCode::TooManyAttempts, too_many)
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(error: sqlx::Error) -> Self {
        error!(%error, "database failure while answering a request");
        if is_temporary(&error) {
            ErrorCode::Unavailable.into()
        } else {
            ErrorCode::Internal.into()
        }
    }
}

/// Whether the same request can succeed later. Everything else is a mistake in the server.
fn is_temporary(error: &sqlx::Error) -> bool {
    match error {
        sqlx::Error::Io(_)
        | sqlx::Error::Tls(_)
        | sqlx::Error::PoolTimedOut
        | sqlx::Error::PoolClosed => true,
        sqlx::Error::Database(error) => error.code().is_some_and(|code| {
            // By class: connection failed, transaction rolled back because of another one, out of
            // resources, and stopped from outside, which includes the limit for a statement and a
            // server that is starting or stopping. Then: lock not available, and a database that
            // accepts no connections.
            ["08", "40", "53", "57"]
                .iter()
                .any(|class| code.starts_with(class))
                || code == "55P03"
                || code == "55000"
        }),
        _ => false,
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(error: anyhow::Error) -> Self {
        error!("cannot answer a request: {error:#}");
        ErrorCode::Internal.into()
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut response = self.code.into_response();
        if let Some(time) = self.retry_after {
            // Rounded up, so that a client that waits for exactly this long is not too early.
            let seconds = time.as_secs() + u64::from(time.subsec_nanos() > 0);
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, seconds.into());
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::accounts;

    #[test]
    fn a_wait_is_rounded_up() {
        for (milliseconds, seconds) in [(1, "1"), (1000, "1"), (1001, "2")] {
            let error = ApiError::from(TooMany(Duration::from_millis(milliseconds)));
            assert_eq!(
                error.into_response().headers()[header::RETRY_AFTER],
                seconds
            );
        }
    }

    /// The tests of the pages use the same examples, so that both keep the same rule.
    #[test]
    fn examples_of_passwords_get_their_code() {
        let examples: HashMap<String, Vec<String>> =
            serde_json::from_str(include_str!("../../tests/passwords.json")).unwrap();
        assert_eq!(examples.len(), 4);
        for (expected, passwords) in examples {
            for password in passwords {
                let code = match accounts::check_password(&password) {
                    Ok(()) => serde_json::json!("accepted"),
                    Err(reason) => serde_json::json!(ApiError::from(reason).code),
                };
                assert_eq!(code, expected, "{password:?}");
            }
        }
    }

    #[test]
    fn errors_of_axum_get_a_code() {
        for (status, code) in [
            (400, ErrorCode::InvalidRequest),
            (404, ErrorCode::NotFound),
            (405, ErrorCode::MethodNotAllowed),
            (413, ErrorCode::RequestTooLarge),
            (415, ErrorCode::UnsupportedMediaType),
            (418, ErrorCode::InvalidRequest),
            (422, ErrorCode::InvalidRequest),
            (500, ErrorCode::Internal),
        ] {
            let status = StatusCode::from_u16(status).unwrap();
            assert_eq!(ErrorCode::from_status(status), code);
        }
    }

    #[test]
    fn answers_without_an_error_are_left_alone() {
        let response = with_code((StatusCode::OK, "text").into_response());
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "text/plain; charset=utf-8"
        );
    }
}
