import { useRef, useState } from 'react';

/**
 * Something that the user has done and that the server has to agree to. Not a mutation of TanStack Query,
 * which would keep the answer for some minutes, and with it a credential.
 */
export function useAction() {
  const [isPending, setPending] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const isRunning = useRef(false);
  /** Returns whether it has worked. Does nothing while the last one is still running. */
  const run = async (action: () => Promise<void>): Promise<boolean> => {
    if (isRunning.current) return false;
    isRunning.current = true;
    setPending(true);
    setError(null);
    try {
      await action();
      return true;
    } catch (error) {
      setError(error);
      return false;
    } finally {
      isRunning.current = false;
      setPending(false);
    }
  };
  return { run, isPending, error, setError };
}
