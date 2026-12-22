/** One count for every menu of the window: only one native menu is up at a time. */
let asked = 0;

/** What a native menu was opened on. The chosen id comes back as a `menu-command` event
    after the popup has closed, so the row is kept until then — and forgotten once `scope`
    (`repository.epoch`) says the panels moved on: the choice would run in the repository
    shown by then. */
export class MenuTarget<T> {
  readonly #scope: () => unknown;
  #held: { value: T; scope: unknown } | null = null;

  constructor(scope: () => unknown = () => null) {
    this.#scope = scope;
  }

  /** On the right-click, before anything is read for its menu. The answer keeps the row and
      is `false` when a newer right-click or another repository took over meanwhile: that
      menu must not open. */
  ask(): (value: T) => boolean {
    const mine = ++asked;
    const scope = this.#scope();
    return (value) => {
      if (mine !== asked || scope !== this.#scope()) return false;
      this.#held = { value, scope };
      return true;
    };
  }

  get value(): T | null {
    return this.#held && this.#held.scope === this.#scope() ? this.#held.value : null;
  }
}
