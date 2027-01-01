import { type App, ApiError, type Connection, type Health, type PanelProps, type Transport, connect, messageOf } from "./api";

type Capabilities = { operations: string[]; server_version?: string };

const isApp = (value: unknown): value is App => {
  const app = value as App | null;
  return typeof app === "object" && app !== null && typeof app.name === "string" && typeof app.path === "string";
};

/** Who is signed in and what the server said since. It is all in memory: a reload or signing out forgets it. */
export class Session {
  phase = $state<"signed-out" | "connecting" | "connected">("signed-out");
  /** Why nobody is signed in, if that was not asked for. */
  problem = $state<string | null>(null);
  /** undefined until the first list arrives. */
  apps = $state.raw<App[] | undefined>();
  appsProblem = $state<string | null>(null);
  health = $state.raw<Health | undefined>();
  healthProblem = $state<string | null>(null);
  serverVersion = $state("");
  #operations = $state.raw<ReadonlySet<string>>(new Set());

  #transport: Transport | undefined;
  #connection: Connection | null = null;
  /** Changes under way, and a count that goes up as each starts and ends: a poll from before or during one is out of date. */
  #changing = 0;
  #changes = 0;
  #listing = 0;
  #listTurn = 0;
  #checking = false;

  constructor(transport?: Transport) {
    this.#transport = transport;
  }

  can = (operation: string) => this.#operations.has(operation);

  /** Bound to this sign-in: whoever keeps it gets nothing from a later one. */
  get api(): PanelProps["api"] {
    const connection = this.#connection;
    return async <T>(path: string, init?: RequestInit) => {
      if (!connection) throw new ApiError("You are disconnected.");
      if ((init?.method ?? "GET").toUpperCase() === "GET") return connection.request<T>(path, init);
      this.#changing += 1;
      this.#changes += 1;
      try {
        return await connection.request<T>(path, init);
      } finally {
        this.#changing -= 1;
        this.#changes += 1;
      }
    };
  }

  async connect(token: string) {
    this.disconnect();
    // A browser refuses other characters in a header, with an error that has the token in it.
    if (!/^[\x20-\x7e]+$/.test(token)) {
      this.problem = "A token has only letters, digits and symbols of ASCII. Copy it again.";
      return;
    }
    this.phase = "connecting";
    const connection = connect(token, () => this.#expire(connection), this.#transport);
    this.#connection = connection;
    try {
      const answer = await connection.request<Capabilities>("/api/capabilities");
      if (connection !== this.#connection) return;
      if (!Array.isArray(answer?.operations)) throw new ApiError("This server does not say what it can do. Is it a NeoCloud server?");
      this.#operations = new Set(answer.operations);
      this.serverVersion = typeof answer.server_version === "string" ? answer.server_version : "";
      this.phase = "connected";
    } catch (error) {
      if (connection !== this.#connection) return;
      this.disconnect();
      this.problem = error instanceof ApiError && error.status === 401 ? "The server did not accept this token. Check it and try again." : messageOf(error);
      return;
    }
    await this.refresh();
  }

  /** Forgets the token and everything that came with it. */
  disconnect = () => {
    this.#connection?.end();
    this.#connection = null;
    this.phase = "signed-out";
    this.problem = null;
    this.apps = undefined;
    this.appsProblem = null;
    this.health = undefined;
    this.healthProblem = null;
    this.serverVersion = "";
    this.#operations = new Set();
    this.#checking = false;
  };

  #expire(connection: Connection) {
    if (connection !== this.#connection || this.phase !== "connected") return;
    this.disconnect();
    this.problem = "The server no longer accepts this token. Connect again to continue.";
  }

  /** Reads the apps, and the health without waiting for it. A failure is in `appsProblem`. */
  refresh = async () => {
    void this.#check();
    await this.#list(false);
  };

  /** A refresh that gives way to everything else, so that it never replaces a page while a change is under way. */
  poll = async () => {
    if (this.phase !== "connected") return;
    void this.#check();
    if (this.#changing === 0 && this.#listing === 0) await this.#list(true);
  };

  /** Shows a deployment before the next list arrives. Its revision is only in that list, so until then there is none, and never the one from before. */
  put(app: App) {
    const others = (this.apps ?? []).filter((other) => other.name !== app.name);
    this.apps = [...others, app].sort((a, b) => (a.name < b.name ? -1 : 1));
  }

  drop(name: string) {
    this.apps = this.apps?.filter((app) => app.name !== name);
  }

  async #list(isPoll: boolean) {
    const connection = this.#connection;
    if (!connection) return;
    const turn = ++this.#listTurn;
    const changes = this.#changes;
    const isCurrent = () => connection === this.#connection && turn === this.#listTurn && (!isPoll || changes === this.#changes);
    this.#listing += 1;
    try {
      const answer = await connection.request<{ apps: unknown }>("/api/apps");
      if (!isCurrent()) return;
      if (!Array.isArray(answer?.apps) || !answer.apps.every(isApp)) throw new ApiError("The server sent a list of projects that this console can't read.");
      this.apps = answer.apps;
      this.appsProblem = null;
    } catch (error) {
      if (isCurrent()) this.appsProblem = messageOf(error);
    } finally {
      this.#listing -= 1;
    }
  }

  async #check() {
    const connection = this.#connection;
    if (!connection || this.#checking || !this.can("GET /api/health")) return;
    this.#checking = true;
    try {
      const health = await connection.request<Health>("/api/health");
      if (connection !== this.#connection) return;
      this.health = health;
      this.healthProblem = null;
    } catch (error) {
      if (connection !== this.#connection) return;
      this.health = undefined;
      this.healthProblem = messageOf(error);
    } finally {
      if (connection === this.#connection) this.#checking = false;
    }
  }
}
