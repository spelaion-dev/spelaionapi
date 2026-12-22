// What a tab sends, and what it shows of it: the core's state, whole, as the core tells it. The
// answer's body stays in the core, and is let go with the tab or when the tab sends again.
import type { CommandError_Serialize as CommandError, DraftItem, SendStateItem } from "./bindings";

export type SendView =
  | { readonly kind: "nothing" }
  /** The core has been asked, and has not given the send its number yet. */
  | { readonly kind: "asked" }
  /** It cannot be sent as it is written: nothing was. */
  | { readonly kind: "refused"; readonly error: CommandError }
  | { readonly kind: "sent"; readonly send: number; readonly state: SendStateItem };

export const NOTHING: SendView = { kind: "nothing" };

/** The core's commands, as a tab uses them. */
export type SendCommands = {
  readonly send: (draft: DraftItem, told: (state: SendStateItem) => void) => Promise<{ readonly send: number } | { readonly error: CommandError }>;
  readonly cancel: (send: number) => void;
  readonly forget: (send: number) => void;
};

function ended(state: SendStateItem): boolean {
  switch (state.kind) {
    case "done":
    case "failed":
    case "cancelled":
      return true;
    case "preparing":
    case "connecting":
    case "waiting":
    case "downloading":
      return false;
    default: {
      const unknown: never = state;
      return unknown;
    }
  }
}

/** Whether a send is on its way: another one waits for its end. */
export function underWay(view: SendView): boolean {
  switch (view.kind) {
    case "asked":
      return true;
    case "sent":
      return !ended(view.state);
    case "nothing":
    case "refused":
      return false;
    default: {
      const unknown: never = view;
      return unknown;
    }
  }
}

/** The sends of one tab, one at a time. */
export class TabSends {
  private readonly core: SendCommands;
  private readonly show: (view: SendView) => void;
  private view: SendView = NOTHING;
  /** Counts what was asked, so what an earlier send still says is not taken for the last one's. */
  private turn = 0;

  constructor(core: SendCommands, show: (view: SendView) => void) {
    this.core = core;
    this.show = show;
  }

  /** Sends `draft`, unless something is on its way: pressing twice never sends twice. */
  async send(draft: DraftItem): Promise<void> {
    if (underWay(this.view)) return;
    this.forget();
    const turn = this.turn;
    this.set({ kind: "asked" });
    // Its first states can come before its number.
    let send: number | null = null;
    let state: SendStateItem = { kind: "preparing" };
    const answer = await this.core.send(draft, (told) => {
      state = told;
      if (send !== null && turn === this.turn) this.set({ kind: "sent", send, state });
    });
    if ("error" in answer) {
      if (turn === this.turn) this.set({ kind: "refused", error: answer.error });
      return;
    }
    send = answer.send;
    if (turn === this.turn) this.set({ kind: "sent", send, state });
    // Its tab closed before it had a number.
    else this.core.forget(send);
  }

  cancel(): void {
    if (this.view.kind === "sent") this.core.cancel(this.view.send);
  }

  /** Lets go of the send and of its answer: one on its way is cancelled. */
  forget(): void {
    this.turn += 1;
    if (this.view.kind === "sent") this.core.forget(this.view.send);
    this.view = NOTHING;
  }

  private set(view: SendView): void {
    this.view = view;
    this.show(view);
  }
}
