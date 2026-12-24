import { expect, it } from 'vitest';
import { credentialOf, settingsOf } from '../test/server';
import { type Problem, progressOf, type Step } from './progress';

const online = (device: 'found' | 'not_found' | 'other_device_found' | 'unknown') =>
  credentialOf({ connection: 'online', device });
const refused = (reason: 'token_revoked' | 'clock_skew') => ({
  reason,
  at: '2026-12-24T00:00:00Z',
});

it.each<[string, Parameters<typeof settingsOf>[0], Step | null, Problem | null]>([
  ['nothing has been done', {}, 'credential', null],
  ['a credential is there', { credentials: [credentialOf()] }, 'connection', null],
  [
    'an old collector still tries',
    { credentials: [credentialOf()], refused_connection: refused('token_revoked') },
    'connection',
    'token_revoked',
  ],
  [
    'another one works, whatever was refused before',
    { credentials: [credentialOf(), online('found')], refused_connection: refused('clock_skew') },
    'reading',
    null,
  ],
  ['it searches', { credentials: [online('unknown')] }, 'device', null],
  ['it finds nothing', { credentials: [online('not_found')] }, 'device', 'device_not_found'],
  [
    'it finds another one',
    { credentials: [online('other_device_found')] },
    'device',
    'different_device',
  ],
  // The collector is disconnected then.
  [
    'the device is that of somebody else',
    { credentials: [credentialOf()], refused_device: 'other_site' },
    'device',
    'device_of_other_site',
  ],
  [
    'the home has another device',
    { credentials: [credentialOf()], refused_device: 'other_device' },
    'device',
    'device_of_this_site_differs',
  ],
  ['a reading is there', { credentials: [], has_reading: true }, null, null],
])('%s', (_, settings, step, problem) => {
  expect(progressOf(settingsOf(settings))).toEqual({ step, problem });
});
