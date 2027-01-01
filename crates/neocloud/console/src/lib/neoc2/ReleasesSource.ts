/** What the release operations of the API answer and take, as in `docs/neocloud-releases.md`, and how the console words it. */

export type Candidate = {
  tag: string;
  sha256: string;
  approved: boolean;
  /** All that the release asks for. A promotion has to name exactly these. */
  requested_grants: string[];
  /** The part that the live version does not have, or that an operator has withdrawn. */
  new_grants: string[];
  held_for: string[];
};

export type ReleaseSource = {
  repository: string;
  asset: string;
  pinned: string | null;
  automatic: boolean;
  paused: boolean;
  /** The tag of the live version, or `null` if it is no release of this source. */
  live: string | null;
  candidate: Candidate | null;
  problem: string | null;
  /** Names the state of the app that this was read from. A change names it again, and the server refuses it once that state is gone. */
  revision?: string;
};

export type PreviewAnswer = {
  outcome: string;
  tag: string;
  sha256: string | null;
  status?: number;
  headers?: Record<string, unknown>;
  body?: string;
  binary?: boolean;
  truncated?: boolean;
  redacted?: boolean;
  problem?: { message?: string } | null;
};

/** What the form holds. Each save sends all of it, because the server keeps nothing that is left out. */
export type Draft = { repository: string; asset: string; pinned: string; automatic: boolean; resume: boolean };

const problems: Record<string, string> = {
  sync_failed: "The release could not be fetched. Check that the repository is public, that the release has the archive, and that the server can reach GitHub. Then sync again.",
  bad_archive: "The archive is no app that this server can run. Correct it in the repository, then sync again.",
  tag_replaced: "A known tag came with other content, so it was refused. Publish the change under a new tag.",
  did_not_start: "The release did not start, and the last working version stays live. Publish a corrected release, or promote this one again.",
};

const holds: Record<string, string> = {
  new_source: "No release of this source was promoted yet.",
  manual: "It needs your promotion, because updates are manual or a newer release came before it.",
  more_grants: "It asks for access that the app does not have now.",
  rolled_back: "Updates are paused since a rollback or a deployment by hand.",
  tried_before: "It was live before, or did not start.",
};

/** A code that a later server adds is shown as it is. */
export const problemText = (code: string): string => problems[code] ?? `The server reports a problem: ${code}`;
export const holdText = (code: string): string => holds[code] ?? code;

export const draftOf = (source: ReleaseSource | null): Draft => ({
  repository: source?.repository ?? "",
  asset: source?.asset ?? "",
  pinned: source?.pinned ?? "",
  automatic: source?.automatic ?? false,
  resume: false,
});

const trimmed = (draft: Draft): Draft => ({ ...draft, repository: draft.repository.trim(), asset: draft.asset.trim(), pinned: draft.pinned.trim() });

export function isChanged(source: ReleaseSource | null, draft: Draft): boolean {
  const before = draftOf(source);
  const after = trimmed(draft);
  return (Object.keys(before) as (keyof Draft)[]).some((field) => before[field] !== after[field]);
}

/** What is surely wrong. The server has the last word on the rest. */
export function draftProblem(draft: Draft): string | null {
  const { repository, asset } = trimmed(draft);
  if (!/^[^/\s]+\/[^/\s]+$/.test(repository)) return "Write the repository as owner/name.";
  if (!/^[^/\s]+\.tar\.gz$/.test(asset)) return "The archive is the exact name of a .tar.gz file in each release.";
  return null;
}

export function sourceBody(draft: Draft) {
  const { pinned, ...rest } = trimmed(draft);
  return { ...rest, pinned: pinned || null };
}

/** What a save does beyond keeping the fields: the person confirms these first. */
export function saveEffects(source: ReleaseSource | null, draft: Draft): string[] {
  const next = trimmed(draft);
  const effects: string[] = [];
  const waiting = source?.candidate?.tag;
  const isOther = source !== null && (source.repository !== next.repository || source.asset !== next.asset);
  if (isOther) effects.push("The live version goes on, but the first release of the new source waits for your promotion.");
  if (waiting && (isOther || (next.pinned && next.pinned !== waiting))) effects.push(`The waiting release ${waiting} is dropped.`);
  if (next.automatic && !source?.automatic) effects.push("Releases that nothing holds go live at a sync without a review, and run with the access that the app has.");
  if (next.automatic && next.resume) effects.push("The pause ends, so the next sync can replace the live version.");
  return effects;
}

/** What a sync did, or `null` if its `problem` says that. */
export function syncNotice(before: ReleaseSource, after: ReleaseSource): string | null {
  if (after.problem) return null;
  if (after.live && after.live !== before.live) return `${after.live} is live now.`;
  const waiting = after.candidate;
  if (!waiting) return "Synced: there is no new release.";
  return waiting.sha256 === before.candidate?.sha256 && waiting.tag === before.candidate.tag
    ? `Synced: ${waiting.tag} still waits.`
    : `${waiting.tag} has arrived and waits for your promotion.`;
}

/** The API answers 404 to a read of the source exactly if the app has none. */
export function isWithoutSource(error: unknown): boolean {
  if (!(error instanceof Error)) return false;
  return (error as Error & { status?: number }).status === 404 || error.message.includes("has no source of releases");
}
