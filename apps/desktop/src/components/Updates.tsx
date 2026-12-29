import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { sizeText } from "../amounts";
import { commands, events } from "../bindings";
import { errorText } from "../errorText";
import { canLeave, type InstallStep, installing, type Offer, offered, percent, type UpdateState } from "../updates";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

/** The line over the workspace when there is a newer version. "Later" takes it away until the app
 *  starts again. */
export function UpdateNotice({ offer, onUpdate, onLater }: { offer: Offer; onUpdate: () => void; onLater: () => void }) {
  const { t } = useTranslation("shell");
  return (
    <div className="update-notice" role="status">
      <span className="update-notice-text">{t("updates.notice", { version: offer.version })}</span>
      <button type="button" className="button" onClick={onUpdate}>
        {t("updates.update")}
      </button>
      <button type="button" className="button" onClick={onLater}>
        {t("updates.later")}
      </button>
    </div>
  );
}

/** Installs an update once the person says so: it says first what the app starting again would
 *  lose, in `warnings`, and whether it `keeps` the open tabs. One that is refused says it, and
 *  changes nothing. */
export function UpdateDialog({ offer, keeps, warnings, onKeep, onClose }: { offer: Offer; keeps: boolean; warnings: readonly string[]; onKeep: () => Promise<unknown>; onClose: () => void }) {
  const { t, i18n } = useTranslation("shell");
  const { version, current, notes } = offer;
  const [step, setStep] = useState<InstallStep>({ kind: "asking" });
  const isThere = useRef(false);
  useEffect(() => {
    isThere.current = true;
    const listening = events.updateProgress.listen(({ payload }) => {
      setStep((now) => (now.kind === "downloading" ? { kind: "downloading", received: payload.received, total: payload.total ?? null } : now));
    });
    return () => {
      isThere.current = false;
      void listening.then((unlisten) => unlisten());
    };
  }, []);

  const install = () => {
    const asked = async (what: ReturnType<typeof commands.downloadUpdate>) => {
      const result = await what;
      return result.status === "ok" ? null : errorText(t, result.error);
    };
    void installing(
      { download: () => asked(commands.downloadUpdate(version)), keep: onKeep, install: () => asked(commands.installUpdate(version)) },
      () => isThere.current,
      setStep,
    );
  };

  const body = () => {
    switch (step.kind) {
      case "asking":
        return (
          <>
            <p className="update-text">{t(keeps ? "updates.restarts" : "updates.restartsWithoutTabs")}</p>
            {warnings.map((warning) => (
              <p key={warning} className="update-text dialog-warning">
                {warning}
              </p>
            ))}
            <p className="update-text">{t("updates.verified")}</p>
            <div className="dialog-actions">
              <button type="button" className="button" data-autofocus onClick={onClose}>
                {t("updates.notNow")}
              </button>
              <button type="button" className="button button-primary" onClick={install}>
                {t("updates.install")}
              </button>
            </div>
          </>
        );
      case "downloading": {
        const received = sizeText(step.received, i18n.language);
        return (
          <>
            <progress className="update-progress" value={percent(step.received, step.total) ?? undefined} max={100} aria-label={t("updates.download")} />
            <p className="update-text">{step.total === null ? t("updates.downloading", { received }) : t("updates.downloadingOf", { received, total: sizeText(step.total, i18n.language) })}</p>
          </>
        );
      }
      case "installing":
        return (
          <p className="update-text" role="status">
            {t("updates.installing")}
          </p>
        );
      case "failed":
        return (
          <>
            <p className="update-text dialog-error" role="alert">
              <Icon name="error" />
              <span>{step.text}</span>
            </p>
            <div className="dialog-actions">
              <button type="button" className="button" data-autofocus onClick={onClose}>
                {t("updates.close")}
              </button>
            </div>
          </>
        );
      default: {
        const unknown: never = step;
        return unknown;
      }
    }
  };

  return (
    <Dialog
      title={t("updates.title")}
      size="md"
      onCancel={() => {
        if (canLeave(step)) onClose();
      }}
    >
      <p className="dialog-text">{t("updates.intro", { version, current })}</p>
      {notes !== null && notes.trim() !== "" && (
        <>
          <h3 className="update-notes-heading">{t("updates.notes")}</h3>
          <div className="update-notes" tabIndex={0} role="region" aria-label={t("updates.notes")}>
            {notes}
          </div>
        </>
      )}
      {body()}
    </Dialog>
  );
}

/** What the last check found, in Settings, and another one now. */
export function UpdateStatus({ update, onCheck, onUpdate }: { update: UpdateState; onCheck: () => void; onUpdate: (offer: Offer) => void }) {
  const { t } = useTranslation("shell");
  const offer = offered(update);
  const line = (): string => {
    switch (update.kind) {
      case "unknown":
        return t("updates.notChecked");
      case "checking":
        return t("updates.checking");
      case "failed":
        return update.text;
      case "checked":
        return t(`updates.${update.found.kind}`, update.found);
      default: {
        const unknown: never = update;
        return unknown;
      }
    }
  };
  return (
    <>
      {update.kind === "failed" ? (
        <p className="dialog-error" role="alert">
          <Icon name="error" />
          <span>{line()}</span>
        </p>
      ) : (
        <p className="dialog-text" role="status">
          {line()}
        </p>
      )}
      <div className="update-actions">
        <button type="button" className="button" aria-disabled={update.kind === "checking"} onClick={() => update.kind !== "checking" && onCheck()}>
          {t("updates.checkNow")}
        </button>
        {offer !== null && (
          <button type="button" className="button button-primary" onClick={() => onUpdate(offer)}>
            {t("updates.update")}
          </button>
        )}
      </div>
    </>
  );
}
