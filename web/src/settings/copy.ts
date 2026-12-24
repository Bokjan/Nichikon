/**
 * Copies the text of an element. Returns `false` if the browser does not allow it, and then the text is
 * at least selected.
 *
 * The usual way only works over HTTPS and on this computer. Over plain HTTP in a home network, the old
 * one is left.
 */
export async function copyText(element: HTMLElement): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(element.textContent ?? '');
    return true;
  } catch {
    const selection = window.getSelection();
    selection?.selectAllChildren(element);
    try {
      return document.execCommand('copy');
    } catch {
      return false;
    }
  }
}
