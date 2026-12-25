import { customType } from 'drizzle-orm/pg-core';

export interface OrderNote {
  readonly by: string;
  readonly text: string;
}

export const bytea = customType<{ data: Buffer }>({ dataType: () => 'bytea' });
