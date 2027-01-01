import { test } from 'node:test';
import assert from 'node:assert/strict';
import plugin from '../plugins/home-assistant-v3/dist/index.mjs';

test('HA property and action writes require real, matching state before publication', async () => {
  const lamps = [
    { entity_id: 'light.room', state: 'on', attributes: { brightness: 204 } },
    { entity_id: 'light.fixed', state: 'on', attributes: {} },
    { entity_id: 'switch.plug', state: 'off', attributes: {} },
    { entity_id: 'sensor.zero', state: '0', attributes: {} },
    { entity_id: 'climate.unit', state: 'off', attributes: { current_temperature: 0 } },
  ];
  const states = new Map(), descriptors = new Map(), sent = [];
  let reply = [], block;
  await plugin.setup({
    capabilities: {has: () => false}, storage: {get: async () => null, getSecret: async () => null},
    scheduler: {setInterval() {}},
    devices: {register: d => descriptors.set(d.deviceId, d), publishState: (id, s) => states.set(id, s.properties)},
    net: {fetch: async (url, options) => {
      const write = options.method === 'POST';
      if (write) {
        sent.push([url.split('/').pop(), JSON.parse(options.body)]);
        if (block) await block;
      }
      return {status: 200, body: new TextEncoder().encode(JSON.stringify(write ? reply : lamps))};
    }},
  });
  const act = (deviceId, action, value) => plugin.onCardAction({deviceId, action, value});
  const light = 'ha-light-room';
  assert.equal(states.get('ha-climate-unit').currentTemp, 0);
  assert.equal(states.get('ha-climate-unit').targetTemp, null);
  assert.equal(descriptors.get('ha-light-fixed').properties.brightness, undefined);
  for (const value of [0, 101, 10.5, null, '5', {}, {brightness: 5, extra: 3}]) {
    await assert.rejects(act(light, 'setBrightness', value));
  }
  await assert.rejects(act('ha-light-fixed', 'brightness', 5));
  await assert.rejects(act('ha-sensor-zero', 'power', true));
  await assert.rejects(act(light, 'bad', false));
  assert.equal(sent.length, 0);
  await act(light, 'brightness', 20);
  assert.deepEqual(sent.at(-1), ['turn_on', {entity_id: 'light.room', brightness: 51}]);
  assert.equal(states.get(light).brightness, 80);
  reply = [lamps[2]];
  await act(light, 'power', false);
  assert.equal(sent.at(-1)[0], 'turn_off');
  assert.equal(states.get(light).power, true);
  reply = [{...lamps[0], attributes: {brightness: 102}}];
  await act(light, 'setBrightness', {brightness: 35});
  assert.equal(states.get(light).brightness, 40);
  let resume;
  block = new Promise(resolve => { resume = resolve; });
  reply = [{...lamps[0], state: 'off', attributes: {}}];
  const inFlight = act(light, 'power', false);
  await act('ha-bridge', 'syncNow');
  assert.equal(states.get(light).brightness, 40);
  resume();
  await inFlight;
  assert.equal(states.get(light).power, false);
  lamps[0] = reply[0];
  await act('ha-bridge', 'syncNow');
  assert.ok(descriptors.get(light).properties.brightness);
  assert.equal(states.get(light).brightness, null);
  reply = [{...lamps[0], state: 'invalid'}];
  await act(light, 'power', true);
  assert.equal(states.get(light).power, false);
  await act('ha-climate-unit', 'setTargetTemp', {temperature: 23});
  assert.equal(sent.at(-1)[1].temperature, 23);
  await act('ha-climate-unit', 'targetTemp', 25);
  assert.equal(sent.at(-1)[1].temperature, 25);
  assert.equal(states.get('ha-climate-unit').targetTemp, null);
});
