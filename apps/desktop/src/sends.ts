// What a tab sends, and what it shows of it: the core's state, whole, as the core tells it. The
// answer's body stays in the core, and is let go with the tab or when the tab sends again.
import type { AskedSendItem_Serialize as AskedSendItem, CommandError_Serialize as CommandError, DraftItem, NextItem_Serialize as NextItem, RecalledItem_Serialize as RecalledItem, RouteAnswerItem, SeenExampleItem_Serialize as SeenExampleItem, SendStateItem_Serialize as SendStateItem, TypedSecretItem } from "./bindings";

/** What the core asks before it sends: some secrets, or whether to send at all. */
export type SendAsk = Exclude<NextItem, { kind: "sent" }>;

/** What the core asks while it opens the way to the server. */
export type RouteAsk = Extract<SendStateItem, { kind: "asking" }>;

/** All that a send can ask the person. */
export type Ask = SendAsk | RouteAsk;

/** What the send of `view` waits for the person to say. */
export function askOf(view: SendView): Ask | null {
  if (view.kind === "waiting") return view.ask;
  return view.kind === "sent" && view.state.kind === "asking" ? view.state : null;
}

/** What is said of one of the history. */
export type PastAnswer = Pick<RecalledItem, "id" | "at" | "environment" | "kept">;

/** What is said of an example. */
export type ExampleAnswer = Pick<SeenExampleItem, "own" | "name" | "description">;

export type SendView =
  | { readonly kind: "nothing" }
  /** The core gets it ready, and may be reading its secrets: it has not been sent. */
  | { readonly kind: "asked" }
  /** It cannot be sent as it is written: nothing was. */
  | { readonly kind: "refused"; readonly error: CommandError }
  /** The core waits for the person: nothing was sent. */
  | { readonly kind: "waiting"; readonly send: number; readonly ask: SendAsk }
  | { readonly kind: "sent"; readonly send: number; readonly state: SendStateItem; readonly unverified: boolean; /** It is one of the history: this is not what the tab just got. */ readonly past?: PastAnswer; /** Nor is this: it is an example of its request. */ readonly example?: ExampleAnswer };

export const NOTHING: SendView = { kind: "nothing" };

type Answer = AskedSendItem | { readonly error: CommandError };

/** The core's commands, as a tab uses them. */
export type SendCommands = {
  /** The number of a new send. The core prepares nothing for it yet. */
  readonly start: () => Promise<number | { readonly error: CommandError }>;
  readonly send: (send: number, draft: DraftItem, told: (state: SendStateItem) => void) => Promise<Answer>;
  readonly answerSecrets: (send: number, typed: TypedSecretItem[]) => Promise<Answer>;
  readonly confirm: (send: number) => Promise<Answer>;
  /** Answers a question of its way, by its number. */
  readonly answerRoute: (send: number, number: number, answer: RouteAnswerItem) => void;
  /** Whether it had not been sent, and will not be. */
  readonly cancel: (send: number) => Promise<boolean>;
  readonly forget: (send: number) => void;
};

/** What a status is, by its first digit. Its number is always beside its color. */
export type Tone = "good" | "plain" | "warning" | "bad";

export function toneOf(status: number): Tone {
  if (status >= 500) return "bad";
  if (status >= 400) return "warning";
  return status >= 200 && status < 300 ? "good" : "plain";
}

function ended(state: SendStateItem): boolean {
  switch (state.kind) {
    case "done":
    case "failed":
    case "cancelled":
      return true;
    case "preparing":
    case "connecting":
    case "asking":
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
    case "waiting":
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

/** Whether what is in sight is what the tab got, and the core knows all of its send. */
export function isGot(view: SendView): boolean {
  return view.kind === "sent" && view.past === undefined && view.example === undefined;
}

/** What was asked once: the core tells its states by one channel, from the first to the last. */
type Turn = { state: SendStateItem; isSent: boolean; unverified: boolean };

/** What a tab has of a send. */
type Shown = { readonly view: SendView; readonly turn: Turn | null; readonly number: number | null };

/** The sends of one tab, one at a time. */
export class TabSends {
  private readonly core: SendCommands;
  private readonly show: (view: SendView) => void;
  private view: SendView = NOTHING;
  /** The last one that was asked, so what an earlier one still says is not taken for its. */
  private turn: Turn | null = null;
  /** The number that the core gave it, once it has one. */
  private number: number | null = null;
  /** What the tab got, while one of the history or an example is in sight: the core has all of it, and the
   *  history may have only its start. */
  private got: Shown | null = null;

  constructor(core: SendCommands, show: (view: SendView) => void) {
    this.core = core;
    this.show = show;
  }

  /** Sends `draft`, unless something is on its way: pressing twice never sends twice. */
  async send(draft: DraftItem): Promise<void> {
    if (underWay(this.view)) return;
    this.forget();
    const turn: Turn = { state: { kind: "preparing" }, isSent: false, unverified: false };
    this.turn = turn;
    this.set({ kind: "asked" });
    const told = (state: SendStateItem) => {
      // Its first states can come before the answer that says that it was sent.
      turn.state = state;
      if (turn.isSent && turn === this.turn && this.number !== null) this.set({ kind: "sent", send: this.number, state, unverified: turn.unverified });
    };
    const number = await this.core.start();
    if (typeof number !== "number") return this.goOn(turn, number);
    if (turn !== this.turn) {
      // Its tab closed, or the person stopped it, before it had a number.
      this.core.forget(number);
      return;
    }
    this.number = number;
    this.goOn(turn, await this.core.send(number, draft, told));
  }

  /** Shows how a send of the history ended, or an example. Nothing is sent, and it gives way to what
   *  is. What the tab got stays, to go `back` to. */
  async recall(load: () => Promise<RecalledItem | SeenExampleItem | null | { readonly error: CommandError }>): Promise<void> {
    if (underWay(this.view)) return;
    const before: Shown = { view: this.view, turn: this.turn, number: this.number };
    const turn: Turn = { state: { kind: "preparing" }, isSent: false, unverified: false };
    this.turn = turn;
    const past = await load();
    if (turn !== this.turn) {
      if (past !== null && !("error" in past)) this.core.forget(past.send);
      return;
    }
    if (past === null) {
      // It is not there any more: what was in sight stays.
      this.turn = before.turn;
      return;
    }
    if (isGot(before.view)) this.got = before;
    else if (before.number !== null) this.core.forget(before.number);
    if ("error" in past) return this.goOn(turn, past);
    this.number = past.send;
    if ("own" in past) {
      const { send, state, own, name, description } = past;
      this.set({ kind: "sent", send, state, unverified: false, example: { own, name, description } });
      return;
    }
    const { send, state, unverified, id, at, environment, kept } = past;
    this.set({ kind: "sent", send, state, unverified, past: { id, at, environment, kept } });
  }

  /** The send that the tab got its answer from, while another one is in sight. */
  gotBefore(): number | null {
    return this.got?.number ?? null;
  }

  /** Shows again what the tab got, after one of the history. */
  back(): void {
    const { got } = this;
    if (got === null) return;
    if (this.number !== null) this.core.forget(this.number);
    this.got = null;
    this.turn = got.turn;
    this.number = got.number;
    this.set(got.view);
  }

  /** Stops showing an example: what the tab got comes back, when there is any. */
  leave(): void {
    if (this.view.kind !== "sent" || this.view.example === undefined) return;
    if (this.got !== null) return this.back();
    this.forget();
    this.set(NOTHING);
  }

  /** What the person typed for the secrets that were asked for. */
  answerSecrets(typed: TypedSecretItem[]): Promise<void> {
    return this.answer("secrets", (send) => this.core.answerSecrets(send, typed));
  }

  /** The person said yes to the send that is asked about. */
  confirm(): Promise<void> {
    return this.answer("confirm", (send) => this.core.confirm(send));
  }

  /** What the person says to the question `number` of the way, which is the one that they saw. With
   *  a no, nothing is sent. */
  answerRoute(number: number, answer: RouteAnswerItem): void {
    if (this.view.kind === "sent" && this.view.state.kind === "asking" && this.view.state.number === number) this.core.answerRoute(this.view.send, number, answer);
  }

  /** What it was refused for was reviewed: it does not say it any more. Nothing is sent. */
  reviewed(): void {
    if (this.view.kind === "refused") this.set(NOTHING);
  }

  /** The person said no: nothing is sent. */
  dismiss(): void {
    if (this.view.kind !== "waiting") return;
    this.forget();
    this.set(NOTHING);
  }

  async cancel(): Promise<void> {
    switch (this.view.kind) {
      case "sent":
        await this.core.cancel(this.view.send);
        return;
      case "waiting":
        return this.dismiss();
      case "asked": {
        const { turn, number } = this;
        // It may have just been sent: then its states say how it ended.
        if (number !== null && !(await this.core.cancel(number))) return;
        if (turn !== this.turn) return;
        this.turn = null;
        this.number = null;
        this.set(NOTHING);
        return;
      }
      case "nothing":
      case "refused":
        return;
      default: {
        const unknown: never = this.view;
        return unknown;
      }
    }
  }

  /** Lets go of the send and of its answer: one that waits is not sent, and one on its way is
   *  cancelled. */
  forget(): void {
    if (this.number !== null) this.core.forget(this.number);
    if (this.got !== null && this.got.number !== null) this.core.forget(this.got.number);
    this.got = null;
    this.turn = null;
    this.number = null;
    this.view = NOTHING;
  }

  /** Answers what is asked, once: the core has it then, and nothing waits any more. */
  private async answer(kind: SendAsk["kind"], ask: (send: number) => Promise<Answer>): Promise<void> {
    const { view, turn } = this;
    if (view.kind !== "waiting" || view.ask.kind !== kind || turn === null) return;
    this.set({ kind: "asked" });
    this.goOn(turn, await ask(view.send));
  }

  private goOn(turn: Turn, answer: Answer): void {
    if ("error" in answer) {
      if (turn !== this.turn) return;
      // The core has let it go.
      this.number = null;
      this.set({ kind: "refused", error: answer.error });
      return;
    }
    const { send, next } = answer;
    // It was let go: the core has forgotten it by its number.
    if (turn !== this.turn) return;
    if (next.kind === "sent") {
      turn.isSent = true;
      turn.unverified = next.unverified;
      this.set({ kind: "sent", send, state: turn.state, unverified: next.unverified });
    } else this.set({ kind: "waiting", send, ask: next });
  }

  private set(view: SendView): void {
    this.view = view;
    this.show(view);
  }
}
