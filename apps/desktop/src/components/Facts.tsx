import type { ReactNode } from "react";

export type Fact = readonly [name: string, value: ReactNode];

/** Names and what they are, which never change places. */
export function Facts({ facts }: { facts: readonly Fact[] }) {
  return (
    <dl className="facts">
      {facts.map(([name, value], at) => (
        <div key={at}>
          <dt>{name}</dt>
          <dd>{value}</dd>
        </div>
      ))}
    </dl>
  );
}
