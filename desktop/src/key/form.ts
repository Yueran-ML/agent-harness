/**
 * What the window for the key works out before it shows or sends anything.
 * Nothing here draws, so all of it can be tried with plain values.
 */

/** One service, as `clavilux setup --list` tells of it. */
export interface ListedService {
  name: string;
  title: string;
  base_url: string;
  own: boolean;
  model: string | null;
  context_window: number | null;
  key_env: string | null;
  key: string;
  /** The page of the service on which a key is made, or null where none is known. */
  key_page: string | null;
}

/** What `clavilux setup --list` answers. */
export interface Listed {
  use: string | null;
  services: ListedService[];
}

/** What is written in the window. */
export interface Form {
  /** Whether a service of the user's own is being added. `name` and `address` are of that one. */
  adding: boolean;
  /** The name of the listed service that the form is about. Empty while one is added. */
  service: string;
  name: string;
  address: string;
  /** Unsaved new-service address, kept separate from an existing endpoint. */
  draftAddress?: string;
  model: string;
  /** How many tokens the model takes, as it was typed. Empty for not said. */
  window: string;
  key: string;
}

const text = (value: unknown): string => (typeof value === 'string' ? value : '');

/**
 * What a person calls a service. One that is known by name has a title. Of one of the
 * user's own the program knows only where it is and gives that address as its title, so
 * such a service is called by the name that its user gave it.
 */
export function called(service: ListedService): string {
  return service.own ? service.name : service.title;
}

/** What a person calls the service of a name. One that the list does not have is called by that name. */
export function serviceCalled(name: string, listed: Listed | null): string {
  const service = listed?.services.find(candidate => candidate.name === name);
  return service ? called(service) : name;
}

/** Read what the shell says is set up. Anything that is not a list of services is none. */
export function listedOf(given: unknown): Listed | null {
  if (given === null || typeof given !== 'object') return null;
  const { use, services } = given as { use?: unknown; services?: unknown };
  if (!Array.isArray(services)) return null;
  const read: ListedService[] = [];
  for (const service of services as unknown[]) {
    if (service === null || typeof service !== 'object') continue;
    const said = service as Record<string, unknown>;
    const name = text(said.name);
    if (name === '') continue;
    const window = said.context_window;
    read.push({
      name,
      title: text(said.title) || name,
      base_url: text(said.base_url),
      own: said.own === true,
      model: text(said.model) || null,
      context_window: typeof window === 'number' && Number.isInteger(window) && window > 0 ? window : null,
      key_env: text(said.key_env) || null,
      key: text(said.key) || 'none',
      key_page: /^https:\/\//.test(text(said.key_page)) ? text(said.key_page) : null,
    });
  }
  return { use: typeof use === 'string' ? use : null, services: read };
}

/**
 * The form as the window opens with it: the service that was asked for, or
 * the one in use, or the first of the list, with what is known of its model.
 * Without any service it begins at a service of the user's own.
 */
export function formFor(listed: Listed, asked: string | null): Form {
  const begin = listed.services.find(service => service.name === asked)
    ?? listed.services.find(service => service.name === listed.use)
    ?? listed.services[0];
  const empty: Form = { adding: true, service: '', name: '', address: '', model: '', window: '', key: '' };
  return chosen(empty, listed, begin?.name ?? null);
}

/**
 * The form after another service was chosen, or after the user chose to add
 * one, which is `null`. What is known of the service takes the place of what
 * stood there, and a key that was typed for another service is not kept.
 */
export function chosen(form: Form, listed: Listed, service: string | null): Form {
  const found = listed.services.find(candidate => candidate.name === service);
  if (!found) return { ...form, address: form.adding ? form.address : form.draftAddress ?? '', adding: true, service: '', model: '', window: '', key: '' };
  return {
    ...form,
    adding: false,
    service: found.name,
    address: found.own ? found.base_url : '',
    ...(form.adding && form.address ? { draftAddress: form.address } : {}),
    model: found.model ?? '',
    window: found.context_window === null ? '' : String(found.context_window),
    key: '',
  };
}

/** The listed service that a form is about, or null while it adds one. */
export function serviceOf(form: Form, listed: Listed): ListedService | null {
  if (form.adding) return null;
  return listed.services.find(service => service.name === form.service) ?? null;
}

/** Whether the service of a form takes a key at all. One that is being added may. */
export function takesKey(form: Form, listed: Listed): boolean {
  const service = serviceOf(form, listed);
  return service === null || service.key_env !== null;
}

/**
 * Whether sending a form changes nothing but the key: it is of the service in use, with the
 * model and the size of its window as they are known.
 *
 * A key is looked for with every request. Which service is asked, at which address and for
 * which model is read when the program starts, so anything else needs a new start.
 *
 * Args:
 *   form: What is written in the window.
 *   listed: The services as they were set up when the window opened.
 *   inUse: The service that the program talks to where none was chosen: the one of its profile.
 */
export function onlyTheKey(form: Form, listed: Listed, inUse: string | null): boolean {
  const service = serviceOf(form, listed);
  if (service === null || service.name !== (listed.use ?? inUse)) return false;
  return form.model.trim() === (service.model ?? '') && tokensOf(form.window) === service.context_window;
}

/**
 * Whether what was stored changed more than a key of the service in use: another service was
 * chosen, or the address, the model or the window of the one in use is another. Where either
 * list is not known, that cannot be ruled out.
 *
 * Args:
 *   before, after: The services as they were set up before and after.
 *   inUse: The service that the program talks to where none was chosen before.
 */
export function changedBeyondKey(before: Listed | null, after: Listed | null, inUse: string | null): boolean {
  if (before === null || after === null) return true;
  const used = before.use ?? inUse;
  if (used !== after.use) return true;
  const was = before.services.find(service => service.name === used);
  const is = after.services.find(service => service.name === used);
  if (!was || !is) return true;
  return was.base_url !== is.base_url || was.model !== is.model || was.context_window !== is.context_window;
}

/** How many tokens were typed: null where nothing was, and NaN where it is no number of tokens. */
export function tokensOf(typed: string): number | null {
  const written = typed.replace(/[\s,_]/g, '');
  if (written === '') return null;
  return /^[1-9]\d{0,11}$/.test(written) ? Number(written) : Number.NaN;
}

// A name of the user's own, as the program takes one (`_NAME` in `apps/setup.py`).
const OWN_NAME = /^[a-z][a-z0-9_-]{0,31}$/;

/**
 * Whether what is typed can be the name of a service of the user's own: it begins with a
 * small letter and goes on with small letters, digits, `-` and `_`, 32 characters at most.
 * The program holds a name to the same, and says so in English only. So the window says it
 * first, in the language of its words.
 */
export function nameFits(typed: string): boolean {
  return OWN_NAME.test(typed.trim());
}

/**
 * Whether enough is written to send it, and none of it is what the window can see to be
 * wrong. The program checks the rest and says what is wrong.
 */
export function complete(form: Form): boolean {
  if (form.model.trim() === '' || Number.isNaN(tokensOf(form.window))) return false;
  return !form.adding || (nameFits(form.name) && form.address.trim() !== '');
}

/**
 * What is sent to `clavilux setup --from-stdin` for a form.
 *
 * An address goes along only for a custom service, and a key
 * only where one was typed and the service takes one.
 */
export function documentOf(form: Form, listed: Listed): Record<string, string | number | null> {
  const document: Record<string, string | number | null> = {
    service: form.adding ? form.name.trim() : form.service,
    model: form.model.trim(),
  };
  if (form.adding || serviceOf(form, listed)?.own) document.base_url = form.address.trim();
  const tokens = tokensOf(form.window);
  if (tokens !== null && !Number.isNaN(tokens)) document.context_window = tokens;
  else if (tokens === null && serviceOf(form, listed)?.context_window != null) document.context_window = null;
  if (form.key.trim() !== '' && takesKey(form, listed)) document.api_key = form.key.trim();
  return document;
}

/**
 * A sentence that the program wrote, as it is shown: with a capital at its
 * beginning and a full stop at its end. The program begins without the one
 * and ends without the other.
 */
export function sentenceOf(said: string, labels?: {
  missingKey: string; invalidAddress: string; invalidSize: string; invalidCredentials: string;
  invalidModel: string; invalidService: string; invalidKey: string;
}): string {
  if (labels) {
    if (/no API key is configured/i.test(said)) return labels.missingKey;
    if (/under 'base_url'|no address|address begins with/i.test(said)) return labels.invalidAddress;
    if (/context_window|number of tokens/i.test(said)) return labels.invalidSize;
    if (/under 'api_key'|cannot be a key/i.test(said)) return labels.invalidKey;
    if (/app[ _]?(?:id|secret)|bot[ _]?id|the secret is|invalid credentials/i.test(said)) return labels.invalidCredentials;
    if (/under 'model'|no model/i.test(said)) return labels.invalidModel;
    if (/the document|under 'service'|no service/i.test(said)) return labels.invalidService;
  }
  const trimmed = said.trim();
  if (trimmed === '') return '';
  const begun = trimmed.charAt(0).toUpperCase() + trimmed.slice(1);
  return /[.!?。！？]$/.test(begun) ? begun : `${begun}.`;
}

/** What the program answered to what was sent: what it stored, or what it says is wrong. */
export type Stored =
  | { kind: 'stored'; name: string; model: string; keyIn: 'keyring' | 'file' | null; missing?: boolean; insecure?: boolean; overrides?: string[] }
  | { kind: 'refused'; said: string; reason?: string };

export function storedOf(answer: unknown): Stored {
  const given = (answer !== null && typeof answer === 'object' ? answer : {}) as {
    stored?: unknown; kind?: unknown; key_in?: unknown; error?: unknown; missing_key?: unknown; insecure?: unknown; overrides?: unknown;
  };
  const stored = given.stored !== null && typeof given.stored === 'object'
    ? given.stored as { name?: unknown; model?: unknown } : null;
  if (stored !== null && typeof stored.name === 'string' && typeof stored.model === 'string') {
    const keyIn = given.key_in === 'keyring' || given.key_in === 'file' ? given.key_in : null;
    return { kind: 'stored', name: stored.name, model: stored.model, keyIn,
      ...(given.missing_key === true && { missing: true }), ...(given.insecure === true && { insecure: true }),
      ...(Array.isArray(given.overrides) && { overrides: given.overrides.filter((key): key is string => typeof key === 'string') }) };
  }
  return { kind: 'refused', said: typeof given.error === 'string' ? given.error : '',
    ...(typeof given.kind === 'string' && { reason: given.kind }) };
}

/** Whether a key is stored for a service, for this address or another: then it can be deleted. */
export function keyKept(service: ListedService): boolean {
  return service.key === 'stored' || service.key === 'stored-for-another-address';
}

/**
 * Whether a key that was typed or pasted has a blank inside it. No key has one, and a key that
 * is copied from a page often brings a line of the page along. The blanks around a key are
 * not sent, so they are no fault.
 */
export function blankInside(key: string): boolean {
  return /\s/.test(key.trim());
}

/**
 * Whether what was written for a model looks like a key: it begins as many keys do, or it is a
 * long run of letters and digits with none of the signs that the names of models have.
 */
export function looksLikeAKey(model: string): boolean {
  const written = model.trim();
  return /^sk-/i.test(written) || /^[A-Za-z0-9_]{40,}$/.test(written);
}

/**
 * Whether the service of a form can be asked for its models: one that is listed, or one that is
 * added and has an address. Its key is the one that is typed, or the one that a session would
 * send. A key with a blank inside it is asked with by nobody.
 */
export function checkable(form: Form): boolean {
  if (/[^\x21-\x7e]/.test(form.key.trim())) return false;
  return form.adding ? form.address.trim() !== '' : form.service !== '';
}

/**
 * What is sent to `clavilux setup --check` for a form: the service, its address where it is
 * added, and the key where one was typed and the service takes one.
 */
export function checkOf(form: Form, listed: Listed): Record<string, string> {
  const document: Record<string, string> = { service: form.adding ? form.name.trim() || 'own' : form.service };
  if (form.adding || serviceOf(form, listed)?.own) document.base_url = form.address.trim();
  if (form.key.trim() !== '' && takesKey(form, listed)) document.api_key = form.key.trim();
  return document;
}

/**
 * The kinds of failure that a check tells, as `clavilux setup --check` names them. On macOS a service or a proxy on the local
 * network that cannot be reached is `local_network`: the computer that it runs on may be off, or the system may not let
 * Clavilux use the local network.
 */
export const failures = ['network', 'local_network', 'timeout', 'key', 'forbidden', 'address', 'busy', 'unknown'] as const;
export type Failure = typeof failures[number];

/** What a check found: the models of the service, or what kind of failure it was. */
export type Checked =
  | { kind: 'models'; models: string[] }
  | { kind: 'failed'; failure: Failure; said: string; missingKey?: boolean };

export function checkedOf(answer: unknown): Checked {
  const given = (answer !== null && typeof answer === 'object' ? answer : {}) as {
    models?: unknown; error?: unknown; kind?: unknown;
  };
  if (Array.isArray(given.models)) {
    const models = given.models.filter((model): model is string => typeof model === 'string' && model !== '');
    return { kind: 'models', models: [...new Set(models)] };
  }
  if (given.kind === 'missing_key') return { kind: 'failed', failure: 'key', said: '', missingKey: true };
  const failure = failures.find(each => each === given.kind) ?? 'unknown';
  return { kind: 'failed', failure, said: typeof given.error === 'string' ? given.error : '' };
}

/** What a deletion did: whether a key was there, or what the program says is wrong. */
export type Forgotten =
  | { kind: 'forgotten'; key: boolean }
  | { kind: 'refused'; said: string };

export function forgottenOf(answer: unknown): Forgotten {
  const given = (answer !== null && typeof answer === 'object' ? answer : {}) as { forgotten?: unknown; error?: unknown };
  const forgotten = given.forgotten !== null && typeof given.forgotten === 'object'
    ? given.forgotten as { key?: unknown } : null;
  if (forgotten !== null) return { kind: 'forgotten', key: forgotten.key === true };
  return { kind: 'refused', said: typeof given.error === 'string' ? given.error : '' };
}

/** The machine that a page lies on, as it is shown beside the way to the page: `platform.deepseek.com`. */
export function hostOf(page: string): string {
  try {
    return new URL(page).host;
  } catch {
    return page;
  }
}
