// Whether the environment that has the key of the updates, `release-signing`, keeps it for a
// release that a person approved: it exists, only `main` reaches it, somebody has to approve
// every job that does, and no administrator can go without it (docs/releasing.md, "The update key").
//
//   node .github/scripts/signing-environment.mjs            ends with an error when a rule is missing
//   node .github/scripts/signing-environment.mjs --report   only says it: for a rehearsal
//
// It runs before any job that names the environment. GitHub makes one that does not exist as soon
// as a job names it, and with no rule: the key would then be given to one that any branch reaches.
//
// It takes GH_TOKEN, which needs `actions: read`, and what every run has: GITHUB_API_URL and
// GITHUB_REPOSITORY. An answer that is not the one expected is an error, in a rehearsal too: a
// release would not know either.
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";

export const ENVIRONMENT = "release-signing";

/**
 * What is missing in `environment`, as GitHub's API gives it (`undefined`: there is none), and in
 * the `branches` that may use it. Nothing when it keeps the key for a release that was approved.
 */
export function missingRules(environment, branches) {
  if (environment === undefined) return [`there is no environment ${ENVIRONMENT}`];
  const missing = [];
  const [branch, ...others] = branches;
  const isOnlyMain = environment.deployment_branch_policy?.custom_branch_policies === true && others.length === 0 && branch?.name === "main" && branch.type === "branch";
  if (!isOnlyMain) missing.push(`${ENVIRONMENT} must have one deployment rule, the branch main, and no other`);
  const reviewers = environment.protection_rules.filter(({ type }) => type === "required_reviewers").flatMap((rule) => rule.reviewers);
  // Also when GitHub does not say it: a release would not know.
  if (environment.can_admins_bypass !== false) missing.push(`${ENVIRONMENT} must not let administrators bypass its rules`);
  if (reviewers.length === 0) missing.push(`${ENVIRONMENT} has no required reviewer, so a tag alone would publish`);
  return missing;
}

async function ask(path) {
  const { GITHUB_API_URL, GITHUB_REPOSITORY, GH_TOKEN } = process.env;
  const response = await fetch(`${GITHUB_API_URL}/repos/${GITHUB_REPOSITORY}/${path}`, {
    headers: { accept: "application/vnd.github+json", authorization: `Bearer ${GH_TOKEN}` },
  });
  if (!response.ok) throw new Error(`GitHub answered ${response.status} when it was asked for ${path}`);
  return response.json();
}

async function main([mode]) {
  if (mode !== undefined && mode !== "--report") throw new Error("usage: signing-environment.mjs [--report]");
  const { environments } = await ask("environments?per_page=100");
  const environment = environments.find(({ name }) => name === ENVIRONMENT);
  const hasBranches = environment?.deployment_branch_policy?.custom_branch_policies === true;
  const branches = hasBranches ? (await ask(`environments/${ENVIRONMENT}/deployment-branch-policies?per_page=100`)).branch_policies : [];
  const missing = missingRules(environment, branches);
  if (missing.length === 0) {
    console.log(`${ENVIRONMENT} is only for main, and a person approves each use of it, administrators too.`);
    return;
  }
  const what = `${missing.join("; ")}. See docs/releasing.md, "The update key".`;
  if (mode === "--report") {
    console.log(`::notice title=Not ready to release::A release would stop here: ${what}`);
    return;
  }
  console.error(`::error::${what} Nothing was built or signed.`);
  process.exitCode = 1;
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  try {
    await main(process.argv.slice(2));
  } catch (error) {
    console.error(`::error::The rules of ${ENVIRONMENT} could not be read: ${error.message}`);
    process.exitCode = 1;
  }
}
