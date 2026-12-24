/** The screens of the account. The licences are listed there, too. */
const ACCOUNT = /^\/(account|licenses)(\/|$)/;

export const isOfAccount = (pathname: string) => ACCOUNT.test(pathname);
