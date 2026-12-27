/*
 * What the worker says to the pages. Only types, since the two cannot share code.
 */

/** Whether the window may show another page now, without losing anything. It answers with a boolean. */
export interface Question {
  readonly kind: 'may_open';
  readonly path: string;
}

/** The window has said yes, and is to show it. */
export interface Order {
  readonly kind: 'open';
  readonly path: string;
}
