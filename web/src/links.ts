/** The pages for links that somebody passes on. Both work without a login. `crates/server/src/resets.rs` has the
 * first path as well. */
export const RESET_PAGE = '/password-reset';
export const INVITATION_PAGE = '/invitation';

/**
 * A link to one of these pages. Its secret follows after a `#`, because browsers do not send that part, so it
 * cannot get into the log of a server or a proxy.
 *
 * The address is the one under which this page has been opened. The server does not know its own.
 */
export const linkTo = (page: string, token: string) => `${window.location.origin}${page}#${token}`;
