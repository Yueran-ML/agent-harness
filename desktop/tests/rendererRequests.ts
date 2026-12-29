import { expect } from 'vitest';
import requests from './renderer-requests.json';

// The same examples are decoded by the Rust tests with the real parameter types.
// Serialize the complete outbound object so a new or renamed field fails the test.
export function expectRendererRequest(method: string, params: unknown, scenario?: string) {
  const matches = requests.filter(sample => sample.method === method && sample.scenario === scenario);
  expect(matches, method).toHaveLength(1);
  // The shell tests separately check absolute paths against the chosen directory.
  // Keep only the file name in this cross-platform fixture.
  const wire = JSON.stringify(params, (key, value) =>
    (key === 'path' || key === 'folder') && typeof value === 'string' ? value.split(/[\\/]/).at(-1) : value);
  expect(JSON.parse(wire), method).toEqual(matches[0].params);
}
