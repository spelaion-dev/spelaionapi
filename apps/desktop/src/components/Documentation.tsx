import { createContext, type ReactNode, useContext, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type CommandError_Serialize as CommandError, type DocAddressItem, type DocBlockItem, type DocInlineItem, type DocumentationItem } from "../bindings";
import { errorText } from "../errorText";
import { EmptyState } from "./EmptyState";

type Read = { readonly kind: "asking" } | { readonly kind: "failed"; readonly error: CommandError } | { readonly kind: "known"; readonly says: DocumentationItem };

/** The folder that its pictures are named from, if there is one. */
const Folder = createContext<string | null>(null);

/** The documentation of a request or a folder as a page (ADR-015). The core reads its Markdown and
 *  gives its parts, which are drawn here as text: no HTML of it is. A link shows its whole address,
 *  which is what is pressed. A picture of a server is asked for only when its button is. */
export function Documentation({ text, folder, empty, onWrite }: { text: string; folder: string | null; empty: string; onWrite: () => void }) {
  const { t } = useTranslation("shell");
  const [read, setRead] = useState<Read>({ kind: "asking" });
  const isEmpty = text.trim() === "";
  useEffect(() => {
    if (isEmpty) return;
    let isLast = true;
    void commands.readDocumentation(text).then((result) => {
      if (isLast) setRead(result.status === "ok" ? { kind: "known", says: result.data } : { kind: "failed", error: result.error });
    });
    return () => {
      isLast = false;
    };
  }, [text, isEmpty]);
  if (isEmpty)
    return (
      <div className="request-section">
        <EmptyState title={empty} text={t("documentation.emptyText")} action={{ label: t("documentation.start"), onClick: onWrite }} />
      </div>
    );
  switch (read.kind) {
    case "asking":
      return <div className="request-section" />;
    case "failed":
      return (
        <p className="field-error request-refused" role="alert">
          {errorText(t, read.error)}
        </p>
      );
    case "known":
      return (
        <section className="request-section" aria-label={t("request.documentation")} tabIndex={0}>
          <div className="documentation">
            <Folder value={folder}>
              <Blocks blocks={read.says.blocks} />
            </Folder>
            {read.says.isCut && <p className="field-help">{t("documentation.cut")}</p>}
          </div>
        </section>
      );
    default: {
      const unknown: never = read;
      return unknown;
    }
  }
}

/** The title of a section is under the ones of the app. */
const HEADINGS = ["h3", "h4", "h5", "h6", "h6", "h6"] as const;

// The parts of a text are never moved: each one is known by its place.
function Blocks({ blocks }: { blocks: readonly DocBlockItem[] }) {
  return blocks.map((block, at) => <Block key={at} block={block} />);
}

function Block({ block }: { block: DocBlockItem }): ReactNode {
  switch (block.kind) {
    case "heading": {
      const Heading = HEADINGS[block.level - 1] ?? "h6";
      return (
        <Heading data-level={block.level}>
          <Inlines inlines={block.inside} />
        </Heading>
      );
    }
    case "paragraph":
      return (
        <p>
          <Inlines inlines={block.inside} />
        </p>
      );
    case "quote":
      return (
        <blockquote>
          <Blocks blocks={block.blocks} />
        </blockquote>
      );
    case "list": {
      const items = block.items.map((item, at) => (
        <li key={at}>
          <Blocks blocks={item} />
        </li>
      ));
      return block.start === null ? <ul>{items}</ul> : <ol start={block.start}>{items}</ol>;
    }
    case "code":
      return (
        <pre tabIndex={0}>
          <code>{block.text}</code>
        </pre>
      );
    case "table":
      return <Table table={block} />;
    case "rule":
      return <hr />;
    default: {
      const unknown: never = block;
      return unknown;
    }
  }
}

function Table({ table: { sides, head, rows } }: { table: Extract<DocBlockItem, { kind: "table" }> }) {
  return (
    <div className="documentation-table" tabIndex={0}>
      <table>
        <thead>
          <tr>
            {head.map((cell, at) => (
              <th key={at} scope="col" data-side={sides[at]}>
                <Inlines inlines={cell} />
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((cells, row) => (
            <tr key={row}>
              {cells.map((cell, at) => (
                <td key={at} data-side={sides[at]}>
                  <Inlines inlines={cell} />
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Inlines({ inlines }: { inlines: readonly DocInlineItem[] }) {
  return inlines.map((inline, at) => <Inline key={at} inline={inline} />);
}

function Inline({ inline }: { inline: DocInlineItem }): ReactNode {
  switch (inline.kind) {
    case "text":
      return inline.text;
    case "code":
      return <code>{inline.text}</code>;
    case "emphasis":
      return (
        <em>
          <Inlines inlines={inline.inside} />
        </em>
      );
    case "strong":
      return (
        <strong>
          <Inlines inlines={inline.inside} />
        </strong>
      );
    case "link": {
      const { address, inside } = inline;
      const [only] = inside;
      // An address that is written as it is says it already.
      const says = inside.length === 1 && only?.kind === "text" ? only.text : null;
      if (says === address.text || `${says}/` === address.text) return <Address address={address} />;
      return (
        <>
          <Inlines inlines={inside} /> (<Address address={address} />)
        </>
      );
    }
    case "picture":
      return <Picture key={inline.address.text} address={inline.address} text={inline.text} />;
    case "lineEnd":
      return <br />;
    default: {
      const unknown: never = inline;
      return unknown;
    }
  }
}

/** What a link goes to. It is no `<a>`: nothing takes the window anywhere. */
function Address({ address }: { address: DocAddressItem }) {
  const { t } = useTranslation("shell");
  const [problem, setProblem] = useState<CommandError | null>(null);
  const { kind, text } = address;
  if (kind !== "web") return <bdi className="documentation-address">{text}</bdi>;
  const open = () =>
    void commands.openDocumentationLink(text).then((result) => {
      setProblem(result.status === "ok" ? null : result.error);
    });
  return (
    <>
      <span
        role="link"
        tabIndex={0}
        className="documentation-address documentation-link"
        title={t("documentation.open")}
        onClick={open}
        onKeyDown={(event) => {
          if (event.key === "Enter" && !event.repeat) open();
        }}
      >
        {text}
      </span>
      {problem !== null && (
        <span className="field-error" role="alert">
          {" "}
          {errorText(t, problem)}
        </span>
      )}
    </>
  );
}

type Shown = "asked" | "waiting" | "shown";

/** A picture. It goes from the core to its element, and never through React's state. One of the
 *  repository is read once it is in sight, and one of a server when its button is pressed. */
function Picture({ address, text }: { address: DocAddressItem; text: string }) {
  const { t } = useTranslation("shell");
  const folder = useContext(Folder);
  const image = useRef<HTMLImageElement>(null);
  const place = useRef<HTMLSpanElement>(null);
  const [shown, setShown] = useState<Shown>("waiting");
  const [problem, setProblem] = useState<CommandError | null>(null);
  const isGone = useRef(false);
  useEffect(() => {
    isGone.current = false;
    return () => {
      isGone.current = true;
    };
  }, []);
  const draw = async (asked: ReturnType<typeof commands.readDocumentationPicture>) => {
    setShown("asked");
    setProblem(null);
    const result = await asked;
    if (isGone.current || !image.current) return;
    if (result.status === "ok") image.current.src = result.data;
    else setProblem(result.error);
    setShown(result.status === "ok" ? "shown" : "waiting");
  };
  const file = address.kind === "file" && folder !== null ? address.file : null;
  useEffect(() => {
    if (file === null || folder === null || !place.current) return;
    const seen = new IntersectionObserver((entries) => {
      if (!entries.some((entry) => entry.isIntersecting)) return;
      seen.disconnect();
      void draw(commands.readDocumentationPicture(folder, file));
    });
    seen.observe(place.current);
    return () => seen.disconnect();
  }, [file, folder]);
  const broken = () => {
    setShown("waiting");
    setProblem({ kind: "noPicture", problem: { kind: "broken" } });
  };
  return (
    <span ref={place} className="documentation-picture">
      <img ref={image} hidden={shown !== "shown"} alt={text === "" ? address.text : text} onError={broken} />
      {shown !== "shown" && (
        <>
          {text === "" ? t("documentation.picture") : t("documentation.pictureOf", { text })} (<bdi className="documentation-address">{address.text}</bdi>)
        </>
      )}
      {address.kind === "web" && shown !== "shown" && (
        <button type="button" className="button" disabled={shown === "asked"} onClick={() => void draw(commands.askForDocumentationPicture(address.text))}>
          {shown === "asked" ? t("documentation.asking") : t("documentation.ask")}
        </button>
      )}
      {problem !== null && (
        <span className="field-error" role="alert">
          {errorText(t, problem)}
        </span>
      )}
    </span>
  );
}
