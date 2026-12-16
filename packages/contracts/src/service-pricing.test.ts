import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { describe, it } from 'node:test';
import {
  defaultOptionIds,
  priceService,
  servicePriceRange,
  type ModifierGroup,
  type ModifierOption,
  type ServiceDefinition,
} from './service-pricing';

const option = (
  id: string,
  name: string,
  adjustment: { fixed: number } | { percentBp: number },
  extra_minutes = 0,
  difficulty_points = 0,
  is_default = false,
): ModifierOption => ({
  id,
  name,
  adjustment_type: 'fixed' in adjustment ? 'fixed' : 'percent',
  amount: 'fixed' in adjustment ? adjustment.fixed : 0,
  percent_bp: 'percentBp' in adjustment ? adjustment.percentBp : 0,
  extra_minutes,
  difficulty_points,
  is_default,
});

const tier: ModifierGroup = {
  id: 'device_tier',
  name: 'Kelas Perangkat',
  selection: 'single',
  required: true,
  max_select: null,
  options: [
    option('standard', 'Laptop Standar', { fixed: 0 }, 0, 0, true),
    option('ultrabook', 'Ultrabook / Tipis', { percentBp: 2000 }, 30, 1),
    option('macbook', 'MacBook', { percentBp: 5000 }, 45, 2),
  ],
};

const keyboard: ServiceDefinition = {
  id: 'svc-keyboard',
  name: 'Ganti Keyboard',
  base_price: 100000,
  base_minutes: 60,
  difficulty_points: 2,
  modifier_groups: [
    {
      id: 'keyboard_mount',
      name: 'Tipe Pemasangan Keyboard',
      selection: 'single',
      required: true,
      max_select: null,
      options: [
        option('clip', 'Non-Tanam / Klip', { fixed: 0 }, 0, 0, true),
        option('screwed', 'Tanam Baut', { fixed: 100000 }, 60, 2),
        option('riveted', 'Tanam Rivet', { fixed: 175000 }, 120, 3),
      ],
    },
    {
      id: 'keyboard_extra',
      name: 'Tambahan Keyboard',
      selection: 'multi',
      required: false,
      max_select: 1,
      options: [
        option('backlight', 'Backlight / RGB', { fixed: 50000 }, 20, 1),
        option('cleaning', 'Pembersihan Dudukan', { fixed: 25000 }, 15, 0),
      ],
    },
    tier,
  ],
};

const battery: ServiceDefinition = {
  id: 'svc-battery',
  name: 'Ganti Baterai',
  base_price: 50000,
  base_minutes: 30,
  difficulty_points: 1,
  modifier_groups: [
    {
      id: 'battery_access',
      name: 'Akses Baterai',
      selection: 'single',
      required: true,
      max_select: null,
      options: [
        option('external', 'Eksternal Lepas-Pasang', { fixed: -50000 }),
        option('internal', 'Internal Baut Standar', { fixed: 0 }, 0, 0, true),
        option('glued', 'Internal Lem / Ultrabook', { fixed: 75000 }, 45, 2),
      ],
    },
    tier,
  ],
};

describe('service price', () => {
  it('charges the base price when only the no-extra defaults are chosen', () => {
    const result = priceService(keyboard, defaultOptionIds(keyboard));
    assert.ok(result.ok);
    assert.equal(result.price.unitPrice, 100000);
    assert.equal(result.price.fixedTotal, 0);
    assert.equal(result.price.percentTotal, 0);
    assert.equal(result.price.minutes, 60);
    assert.equal(result.price.difficultyPoints, 2);
    assert.deepEqual(
      result.price.modifiers.map((m) => m.option_name),
      ['Non-Tanam / Klip', 'Laptop Standar'],
    );
  });

  it('adds fixed amounts and a percentage of the base price, never of the other extras', () => {
    // Chosen in a different order than the screen shows them: the receipt still follows the screen.
    const result = priceService(keyboard, ['macbook', 'screwed', 'backlight']);
    assert.ok(result.ok);
    assert.equal(result.price.fixedTotal, 150000);
    assert.equal(result.price.percentTotal, 50000);
    assert.equal(result.price.unitPrice, 300000);
    assert.equal(result.price.minutes, 60 + 60 + 20 + 45);
    assert.equal(result.price.difficultyPoints, 2 + 2 + 1 + 2);
    assert.deepEqual(
      result.price.modifiers.map((m) => [m.option_id, m.price_delta]),
      [
        ['screwed', 100000],
        ['backlight', 50000],
        ['macbook', 50000],
      ],
    );
  });

  it('can take the percentage of the base plus fixed extras, when a shop prefers that', () => {
    const result = priceService(keyboard, ['macbook', 'screwed', 'backlight'], 'base_and_fixed');
    assert.ok(result.ok);
    assert.equal(result.price.percentTotal, 125000);
    assert.equal(result.price.unitPrice, 375000);
  });

  it('lets a negative option make the labor free, but never charges below zero', () => {
    const free = priceService(battery, ['external', 'standard']);
    assert.ok(free.ok);
    assert.equal(free.price.fixedTotal, -50000);
    assert.equal(free.price.unitPrice, 0);

    const ultrabook = priceService(battery, ['external', 'ultrabook']);
    assert.ok(ultrabook.ok);
    assert.equal(ultrabook.price.unitPrice, 10000);

    const cheap: ServiceDefinition = { ...battery, base_price: 30000 };
    const floored = priceService(cheap, ['external', 'standard']);
    assert.ok(floored.ok);
    assert.equal(floored.price.unitPrice, 0);

    // The percentage of a job that the discount already made free is nothing, not a refund.
    const negativeBasis = priceService(cheap, ['external', 'macbook'], 'base_and_fixed');
    assert.ok(negativeBasis.ok);
    assert.equal(negativeBasis.price.percentTotal, 0);
    assert.equal(negativeBasis.price.unitPrice, 0);
  });

  it('rounds each percentage to the nearest rupiah, half up', () => {
    const service = (base_price: number, percentBp: number): ServiceDefinition => ({
      id: 'svc',
      name: 'Jasa',
      base_price,
      base_minutes: 0,
      difficulty_points: 0,
      modifier_groups: [
        {
          id: 'g',
          name: 'Grup',
          selection: 'single',
          required: true,
          max_select: null,
          options: [option('p', 'Persen', { percentBp })],
        },
      ],
    });
    const percentOf = (base: number, bp: number) => {
      const result = priceService(service(base, bp), ['p']);
      assert.ok(result.ok);
      return result.price.percentTotal;
    };
    assert.equal(percentOf(75000, 3000), 22500);
    assert.equal(percentOf(50001, 2500), 12500);
    assert.equal(percentOf(25001, 5000), 12501);
    assert.equal(percentOf(100000, 3333), 33330);
  });

  it('refuses a selection the cashier could not have made', () => {
    const refused = (ids: string[]) => {
      const result = priceService(keyboard, ids);
      assert.equal(result.ok, false);
      return result.ok ? '' : result.error;
    };
    assert.equal(refused(['clip', 'screwed', 'standard']), 'Pilih satu saja untuk Tipe Pemasangan Keyboard.');
    assert.equal(refused(['standard']), 'Pilih Tipe Pemasangan Keyboard.');
    assert.equal(refused(['clip', 'standard', 'not-an-option']), 'Opsi tidak dikenal untuk layanan ini.');
    assert.equal(refused(['clip', 'standard', 'clip']), 'Opsi dipilih lebih dari sekali.');
    assert.equal(refused(['clip', 'standard', 'backlight', 'cleaning']), 'Maksimal 1 pilihan untuk Tambahan Keyboard.');
    // An option of another service is unknown here even if it exists elsewhere.
    assert.equal(refused(['clip', 'standard', 'glued']), 'Opsi tidak dikenal untuk layanan ini.');
  });

  it('gives the estimate range of a job still waiting for diagnosis', () => {
    assert.deepEqual(servicePriceRange(keyboard), { min: 100000, max: 100000 + 175000 + 50000 + 50000 });
    assert.deepEqual(servicePriceRange(battery), { min: 0, max: 50000 + 75000 + 25000 });
  });
});

interface SeedOption extends Omit<ModifierOption, 'id'> {
  code: string;
}
interface SeedGroup extends Omit<ModifierGroup, 'id' | 'options'> {
  code: string;
  scope: 'global' | 'service';
  options: SeedOption[];
}
interface SeedService {
  sku: string;
  name: string;
  category: string;
  base_price: number;
  base_minutes: number;
  difficulty_points: number;
  diagnosis_required: boolean;
  modifier_groups: string[];
}
interface Seed {
  version: number;
  percent_basis: 'base' | 'base_and_fixed';
  categories: { code: string; name: string; sort_order: number }[];
  modifier_groups: SeedGroup[];
  services: SeedService[];
}

describe('laptop service catalog seed', () => {
  const seed: Seed = JSON.parse(
    readFileSync(new URL('../../db/seeds/laptop-service-catalog.json', import.meta.url), 'utf8'),
  );
  const groups = new Map(seed.modifier_groups.map((group) => [group.code, group]));
  const definition = (service: SeedService): ServiceDefinition => ({
    id: service.sku,
    name: service.name,
    base_price: service.base_price,
    base_minutes: service.base_minutes,
    difficulty_points: service.difficulty_points,
    modifier_groups: service.modifier_groups.map((code) => {
      const group = groups.get(code)!;
      return {
        id: group.code,
        name: group.name,
        selection: group.selection,
        required: group.required,
        max_select: group.max_select,
        options: group.options.map(({ code: optionCode, ...rest }) => ({ id: `${group.code}.${optionCode}`, ...rest })),
      };
    }),
  });

  // The shop's printed price list, "Daftar Harga Servis Laptop": section, name, and starting price
  // of each service, in the order printed.
  it('matches the published price list, section by section', () => {
    const categories = new Map(seed.categories.map((c) => [c.code, c.name]));
    const printed = [
      ['Hardware & Upgrade', 'Mati Total', 199000],
      ['Hardware & Upgrade', 'Ganti Layar', 100000],
      ['Hardware & Upgrade', 'Ganti Keyboard', 100000],
      ['Hardware & Upgrade', 'Port Charger', 100000],
      ['Hardware & Upgrade', 'Ganti Baterai', 50000],
      ['Hardware & Upgrade', 'Upgrade SSD', 50000],
      ['Hardware & Upgrade', 'Upgrade RAM', 50000],
      ['Hardware & Upgrade', 'Repair Engsel', 100000],
      ['Hardware & Upgrade', 'Speaker Sember', 100000],
      ['Software & Perbaikan', 'Instal Windows', 50000],
      ['Software & Perbaikan', 'Instal Software', 25000],
      ['Software & Perbaikan', 'Aktivasi', 25000],
      ['Software & Perbaikan', 'BlueScreen', 75000],
      ['Software & Perbaikan', 'BlackScreen', 100000],
      ['Software & Perbaikan', 'No Display', 150000],
      ['Software & Perbaikan', 'Layar Blank', 150000],
      ['Software & Perbaikan', 'Keyboard Error', 50000],
      ['Software & Perbaikan', 'Wifi Error', 25000],
    ];
    assert.deepEqual(
      seed.services.map((s) => [categories.get(s.category), s.name, s.base_price]),
      printed,
    );
    assert.deepEqual([...categories.values()], ['Hardware & Upgrade', 'Software & Perbaikan']);
  });

  // The list prices are "mulai dari": no choice of options may quote less than that.
  it('never quotes a service below its starting price', () => {
    for (const service of seed.services) {
      const range = servicePriceRange(definition(service), seed.percent_basis);
      assert.equal(range.min, service.base_price, service.sku);
    }
  });

  it('lists the 18 services the shop offers, each once', () => {
    assert.equal(seed.services.length, 18);
    assert.equal(new Set(seed.services.map((s) => s.sku)).size, 18);
    assert.equal(new Set(seed.services.map((s) => s.name)).size, 18);
  });

  it('only refers to categories and modifier groups that exist, each listed once', () => {
    const categories = new Set(seed.categories.map((c) => c.code));
    assert.equal(categories.size, seed.categories.length);
    assert.equal(groups.size, seed.modifier_groups.length);
    for (const service of seed.services) {
      assert.ok(categories.has(service.category), `${service.sku}: kategori ${service.category}`);
      assert.equal(new Set(service.modifier_groups).size, service.modifier_groups.length, service.sku);
      for (const code of service.modifier_groups) assert.ok(groups.has(code), `${service.sku}: grup ${code}`);
    }
    for (const group of seed.modifier_groups) {
      assert.equal(new Set(group.options.map((o) => o.code)).size, group.options.length, group.code);
    }
  });

  it('gives each required single choice exactly one default, so a job is added in one tap', () => {
    for (const group of seed.modifier_groups) {
      const defaults = group.options.filter((o) => o.is_default).length;
      if (group.selection === 'single' && group.required) assert.equal(defaults, 1, group.code);
      else assert.equal(defaults, 0, group.code);
      if (group.selection === 'single') assert.equal(group.max_select, null, group.code);
    }
  });

  it('keeps money in whole thousands of rupiah and percentages in basis points', () => {
    for (const service of seed.services) {
      assert.ok(service.base_price > 0 && service.base_price % 1000 === 0, service.sku);
      assert.ok(Number.isInteger(service.base_minutes) && service.base_minutes > 0, service.sku);
    }
    for (const group of seed.modifier_groups) {
      for (const o of group.options) {
        const where = `${group.code}.${o.code}`;
        if (o.adjustment_type === 'fixed') assert.ok(o.amount % 1000 === 0 && o.percent_bp === 0, where);
        else assert.ok(o.amount === 0 && Number.isInteger(o.percent_bp) && o.percent_bp > 0, where);
        assert.ok(Number.isInteger(o.extra_minutes) && o.extra_minutes >= 0, where);
        assert.ok(Number.isInteger(o.difficulty_points) && o.difficulty_points >= 0, where);
      }
    }
  });

  it('prices every service at its base with the defaults, and every combination within reason', () => {
    for (const service of seed.services) {
      const def = definition(service);
      const result = priceService(def, defaultOptionIds(def), seed.percent_basis);
      assert.ok(result.ok, `${service.sku}: ${result.ok ? '' : result.error}`);
      assert.equal(result.price.unitPrice, service.base_price, service.sku);

      const range = servicePriceRange(def, seed.percent_basis);
      assert.ok(range.min >= 0 && range.min <= service.base_price, `${service.sku}: min ${range.min}`);
      assert.ok(range.max >= service.base_price && range.max <= 2_000_000, `${service.sku}: max ${range.max}`);
    }
  });
});
