// The tables of a small shop, as a project writes them: imports with no extension, a type imported without `type`, SQL
// in conditions and defaults. tests/node/extract.test.mjs holds what `delurio extract` makes of them.
import { sql } from 'drizzle-orm';
import { bigint, check, index, integer, jsonb, pgEnum, pgTable, primaryKey, text, timestamp, uniqueIndex, uuid, varchar } from 'drizzle-orm/pg-core';

import { bytea, OrderNote } from './types';

export const orderState = pgEnum('order_state', ['open', 'paid', 'sent']);

export const customers = pgTable(
  'shop_customers',
  {
    id: uuid('id').primaryKey().defaultRandom(),
    email: varchar('email', { length: 254 }).notNull(),
    name: text('name'),
    avatar: bytea('avatar'),
    joinedAt: timestamp('joined_at', { withTimezone: true }).notNull().defaultNow(),
  },
  (t) => [uniqueIndex('customers_email').on(sql`lower(${t.email})`)],
);

export const orders = pgTable(
  'shop_orders',
  {
    id: uuid('id').primaryKey(),
    customerId: uuid('customer_id')
      .notNull()
      .references(() => customers.id, { onDelete: 'cascade' }),
    placedBy: uuid('placed_by').references(() => customers.id, { onDelete: 'set null' }),
    number: integer('number').notNull().unique(),
    state: orderState('state').notNull().default('open'),
    total: bigint('total', { mode: 'number' }).notNull().default(0),
    notes: jsonb('notes').$type<OrderNote[]>(),
    cancelledAt: timestamp('cancelled_at', { withTimezone: true }),
  },
  (t) => [
    // one open order a customer
    uniqueIndex('orders_one_open')
      .on(t.customerId, t.state)
      .where(sql`${t.cancelledAt} IS NULL
        AND ${t.state} = ${'open'}`),
    index('orders_customer').on(t.customerId),
    check('orders_total_positive', sql`${t.total} >= 0`),
  ],
);

export const orderTags = pgTable(
  'shop_order_tags',
  {
    orderId: uuid('order_id')
      .notNull()
      .references(() => orders.id, { onDelete: 'cascade' }),
    tag: text('tag').notNull(),
  },
  (t) => [primaryKey({ columns: [t.orderId, t.tag] })],
);
