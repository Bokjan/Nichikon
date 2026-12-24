import { expect, it } from 'vitest';
import type { SiteSettings } from '../api/client';
import { credentialOf, settingsOf } from '../test/server';
import { type Problem, progressOf, type Step } from './progress';

const online = (device: SiteSettings['credentials'][number]['device']) =>
  credentialOf({ connection: 'online', device });
const refused = (reason: 'token_revoked' | 'clock_skew') => ({
  reason,
  at: '2026-12-24T00:00:00Z',
});

const other = (
  registration: NonNullable<SiteSettings['other_device']>['registration'],
  was_registered = false,
) => ({
  credentials: [online('other_device_found')],
  other_device: {
    key: 'a1',
    product_code: null,
    serial_number: null,
    was_registered,
    registration,
  },
});
const device = {
  id: 5,
  product_code: null,
  serial_number: null,
  bound_at: '2026-12-24T00:00:00Z',
  has_reading: false,
};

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
  [
    'it has not noticed the release yet',
    { credentials: [online('found')], had_device: true },
    'device',
    null,
  ],
  ['it searches', { credentials: [online('unknown')] }, 'device', null],
  ['it finds nothing', { credentials: [online('not_found')] }, 'device', 'device_not_found'],
  [
    'it changes to the device of the home',
    { credentials: [online('other_device_found')] },
    'device',
    null,
  ],
  ['it finds a new one', { ...other('possible'), device }, 'device', 'new_device'],
  ['it finds a former one', { ...other('possible', true), device }, 'device', 'former_device'],
  ['it finds one after a release', other('possible'), 'device', 'unconfirmed_device'],
  ['it finds the released one', other('possible', true), 'device', 'released_device'],
  [
    'it finds several',
    { credentials: [online('several_devices_found')] },
    'device',
    'several_devices',
  ],
  [
    'one of two finds several',
    { credentials: [online('several_devices_found'), online('found')] },
    'reading',
    null,
  ],
  [
    'it found several before it was stopped',
    { credentials: [credentialOf({ device: 'several_devices_found' })] },
    'connection',
    null,
  ],
  ['it is too old to change', other('by_hand'), 'device', 'new_device_by_hand'],
  ['the new one is that of somebody else', other('other_site'), 'device', 'device_of_other_site'],
  [
    'the new one is known better than what was refused',
    { ...other('possible'), refused_device: 'other_device' },
    'device',
    'unconfirmed_device',
  ],
  [
    'another collector reads the right one',
    { ...other('device_in_use'), credentials: [online('other_device_found'), online('found')] },
    'reading',
    null,
  ],
  [
    'the second of two finds it',
    { credentials: [online('not_found'), online('found')] },
    'reading',
    null,
  ],
  [
    'one of two has not looked yet',
    { credentials: [online('unknown'), online('not_found')] },
    'device',
    'device_not_found',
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
  [
    'a reading is there',
    { credentials: [], device: { ...device, has_reading: true }, has_reading: true },
    null,
    null,
  ],
  [
    'the readings are those of the device before',
    { credentials: [online('found')], device, had_device: true, has_reading: true },
    'reading',
    null,
  ],
  [
    'the readings are those of a released device',
    { ...other('possible'), has_reading: true },
    'device',
    'unconfirmed_device',
  ],
])('%s', (_, settings, step, problem) => {
  expect(progressOf(settingsOf(settings))).toEqual({ step, problem });
});
