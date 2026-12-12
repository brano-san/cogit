import { answerHostKey, hostKeyQuestions, onHostKeyAsked, onHostKeyWithdrawn, type HostKeyAsk } from "$lib/ipc";

export function queued(asks: readonly HostKeyAsk[], ask: HostKeyAsk): HostKeyAsk[] {
  return asks.some((known) => known.id === ask.id) ? [...asks] : [...asks, ask];
}

export function withdrawn(asks: readonly HostKeyAsk[], id: number): HostKeyAsk[] {
  return asks.filter((ask) => ask.id !== id);
}

class HostKeyQueue {
  asks = $state.raw<HostKeyAsk[]>([]);
  current = $derived<HostKeyAsk | null>(this.asks[0] ?? null);
  sending = $state<number | null>(null);
  failure = $state<string | null>(null);

  add(ask: HostKeyAsk): void {
    this.asks = queued(this.asks, ask);
  }

  withdraw(id: number): void {
    if (this.current?.id === id) this.failure = null;
    if (this.sending === id) this.sending = null;
    this.asks = withdrawn(this.asks, id);
  }

  async answer(id: number, accept: boolean): Promise<void> {
    if (this.current?.id !== id || this.sending !== null) return;
    this.sending = id;
    this.failure = null;
    try {
      await answerHostKey(id, accept);
      this.withdraw(id);
    } catch (err) {
      if (this.current?.id === id) this.failure = err instanceof Error ? err.message : String(err);
    } finally {
      if (this.sending === id) this.sending = null;
    }
  }

  listen(): () => void {
    const stops = [onHostKeyAsked((ask) => this.add(ask)), onHostKeyWithdrawn((id) => this.withdraw(id))];
    void hostKeyQuestions().then((pending) => {
      for (const ask of pending) this.add(ask);
    });
    return () => {
      for (const stop of stops) void stop.then((unlisten) => unlisten()).catch(() => {});
    };
  }
}

export const hostKeys = new HostKeyQueue();
