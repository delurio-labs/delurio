import { z } from 'zod';

export const signUpSchema = z.object({
  email: z.email().max(254),
  password: z
    .string()
    .min(12)
    .max(128)
    .refine((value) => value.trim() === value),
  plan: z.enum(['free', 'team']).default('free'),
  terms: z.literal(true),
  age: z.int().min(18).max(150).optional(),
});
export type SignUp = z.infer<typeof signUpSchema>;
