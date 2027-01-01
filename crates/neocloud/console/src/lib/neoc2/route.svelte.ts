/** The sections of a project in the order of the navigation, each with the operation that the server needs for it. */
export const sections = [
  { id: "overview", title: "Overview", group: "Build", needs: "GET /api/apps/{app}" },
  { id: "code", title: "Code", group: "Build", needs: "GET /api/apps/{app}/deployments/{version}" },
  { id: "deployments", title: "Deployments", group: "Build", needs: "GET /api/apps/{app}/deployments" },
  { id: "releases", title: "Releases", group: "Build", needs: "GET /api/apps/{app}/source" },
  { id: "access", title: "Access", group: "Build", needs: "GET /api/apps/{app}/access" },
  { id: "logs", title: "Logs", group: "Activity", needs: "GET /api/apps/{app}/logs" },
  { id: "invoke", title: "Test request", group: "Activity", needs: "POST /api/apps/{app}/invoke" },
] as const;
export const sectionGroups = ["Build", "Activity"] as const;
/** Replaces only the live version that its revision names. Without it, no new version is offered: a plain deployment could bring back an app that was removed. */
export const REPLACE = "POST /api/apps/{app}/replace";
export const REMOVE = "DELETE /api/apps/{app}";

export type Section = (typeof sections)[number]["id"];
/** What a project's page shows: a section, or the form for its next version. */
export type ProjectView = Section | "deploy";
export type Route = { page: "projects" } | { page: "new" } | { page: "project"; app: string; view: ProjectView };

export const titleOf = (view: ProjectView) => sections.find((s) => s.id === view)?.title ?? "Deploy";
const isView = (text: string): text is ProjectView => text === "deploy" || sections.some((s) => s.id === text);

export const projectsHref = "#/";
export const newHref = "#/new";
export const projectHref = (app: string, view: ProjectView = "overview") => `#/p/${app}${view === "overview" ? "" : `/${view}`}`;

/** Anything unknown is the list of projects. */
function parse(hash: string): Route {
  if (hash === newHref) return { page: "new" };
  const [, app, view = "overview"] = /^#\/p\/([a-z0-9-]+)(?:\/([a-z]+))?\/?$/.exec(hash) ?? [];
  return app && isView(view) ? { page: "project", app, view } : { page: "projects" };
}

/** The page is in the fragment of the URL, which survives a reload and never gets to the server. */
class Router {
  hash = $state(window.location.hash || projectsHref);
  route = $derived(parse(this.hash));
  constructor() {
    window.addEventListener("hashchange", () => (this.hash = window.location.hash || projectsHref));
  }
  /** `replace` leaves no way back to a page that is gone. */
  go(href: string, { replace = false } = {}) {
    if (replace) window.history.replaceState(null, "", href);
    else window.location.hash = href;
    this.hash = href;
  }
}

export const router = new Router();
