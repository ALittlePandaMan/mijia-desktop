export interface Component<S, R extends HTMLElement = HTMLElement> {
  root: R;
  update(state: S): void;
  destroy?(): void;
}

/** Keep one active draft, with the most recent caller state ready after a gesture. */
export function deferDuringGesture<S>(paint: (state: S) => void) {
  let latest: S;
  let pending = false;
  let interacting = false;
  return {
    get interacting() { return interacting; },
    update(state: S) {
      latest = state;
      pending = interacting;
      if (!pending) paint(state);
    },
    begin() { interacting = true; },
    end() {
      interacting = false;
      if (pending) {
        pending = false;
        paint(latest);
      }
    },
  };
}
