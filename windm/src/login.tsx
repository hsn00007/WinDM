// Sign in (phase 7, Round G; owner's answers 2026-11-30): a site or an FTP / SFTP server asked for a user name and
// password. In the Download file window's look (same head, FormRow fields and footer; no new design). The login is
// kept in memory for that download until WinDM closes, never saved (engine/login.rs).
import { useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { makeStyles } from "@fluentui/react-components";
import { api } from "./api";
import { NameIcon } from "./fileicon";
import { Button } from "./ui/Button";
import { Field } from "./ui/Field";
import { Grow } from "./ui/Card";
import { FormRow, Note, useQuiet, WindowBody, WindowFooter } from "./ui/Window";
import { c } from "./theme";

export interface PendingLogin {
  taskId: string;
  host: string;
  name: string;
  /** "site", "FTP" or "SFTP" */
  kind: string;
  /** The last user name / password was refused. */
  wrong: boolean;
}

const useStyles = makeStyles({
  head: { display: "flex", alignItems: "center", gap: "12px", minWidth: 0 },
  text: { flex: 1, minWidth: 0, display: "flex", flexDirection: "column", gap: "2px" },
  name: { fontSize: "14px", lineHeight: "20px", fontWeight: 600, color: c.text, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  line: { fontSize: "12px", lineHeight: "16px", color: c.text2, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  fields: { display: "flex", flexDirection: "column", gap: "8px" },
  grow: { flex: 1, minWidth: 0 },
  hint: { fontSize: "12px", lineHeight: "16px", color: c.text2 },
});

export function LoginWindow({ pending }: { pending: PendingLogin }) {
  const s = useStyles();
  const quiet = useQuiet();
  const [user, setUser] = useState("");
  const [password, setPassword] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const where = pending.kind === "site" ? pending.host : `${pending.kind} server ${pending.host}`;
  const submit = async () => {
    if (!user.trim() || busy) return;
    setBusy(true);
    try {
      await api.signIn(pending.taskId, user.trim(), password);
      getCurrentWindow().destroy();
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  };
  return (
    <WindowBody role="dialog" aria-label="Sign in">
      <div className={s.head}>
        <NameIcon name={pending.name} category="other" size={32} />
        <span className={s.text}>
          <span className={s.name} title={pending.name}>
            {pending.name}
          </span>
          <span className={s.line} title={where}>
            {where} asks for a user name and password.
          </span>
        </span>
      </div>
      {pending.wrong && <Note tone="warning">The user name or password wasn't accepted. Try again.</Note>}
      {error && <Note tone="warning">{error}</Note>}
      <form
        className={s.fields}
        onSubmit={(e) => {
          e.preventDefault();
          submit();
        }}
      >
        <FormRow label="User name">
          <Field className={s.grow} value={user} autoFocus autoComplete="username" onChange={(_, d) => setUser(d.value)} />
        </FormRow>
        <FormRow label="Password">
          <Field className={s.grow} type="password" value={password} autoComplete="current-password" onChange={(_, d) => setPassword(d.value)} />
        </FormRow>
        {/* Enter in either field signs in */}
        <button type="submit" hidden />
      </form>
      <span className={s.hint}>Kept only for this download, until WinDM closes.</span>
      <WindowFooter>
        <Grow />
        <Button look="subtle" className={quiet} onClick={() => getCurrentWindow().destroy()}>
          Cancel
        </Button>
        <Button look="primary" disabled={!user.trim() || busy} onClick={submit}>
          Sign in
        </Button>
      </WindowFooter>
    </WindowBody>
  );
}
