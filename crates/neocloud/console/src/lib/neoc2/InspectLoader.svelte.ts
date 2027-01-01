import { messageOf } from "./InspectTypes";

/** One read of the API that can be repeated. Only the latest request counts, and none does after `stop`. */
export class Loader<T> {
  data = $state.raw<T>();
  error = $state<string>();
  pending = $state(false);
  #request?: AbortController;

  /** Keeps what it has while it loads, unless `clear` says that this is about something else now. */
  async load(read: (signal: AbortSignal) => Promise<T>, clear = false): Promise<void> {
    this.#request?.abort();
    const request = new AbortController();
    this.#request = request;
    this.pending = true;
    this.error = undefined;
    if (clear) this.data = undefined;
    try {
      const data = await read(request.signal);
      if (this.#request === request) this.data = data;
    } catch (error) {
      if (this.#request === request) this.error = messageOf(error);
    } finally {
      if (this.#request === request) this.pending = false;
    }
  }

  stop() {
    this.#request?.abort();
    this.#request = undefined;
  }
}
