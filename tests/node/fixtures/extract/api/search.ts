import { z } from 'zod';

export const searchSchema = z.object({
  q: z.string().regex(/^[a-z ]+$/),
  tag: z.union([z.string(), z.array(z.string()).max(10)]).transform((v) => (Array.isArray(v) ? v : [v])),
  since: z.date().optional(),
});
