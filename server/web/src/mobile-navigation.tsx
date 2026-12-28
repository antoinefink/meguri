// SPDX-License-Identifier: MIT
// W3: one bar on narrow screens. The pages used every day stay visible; the
// account menu is a disclosure of ordinary links, as in the Accounts rows.
import { useEffect, useId, useRef, useState } from "react";
import type { ReactNode } from "react";
import { Button, Sidebar, SidebarGroup, SidebarMenu } from "./ui";

// The same width as the narrow rules in style.css.
const narrowScreen = "(max-width: 48rem)";
export function useNarrowScreen() {
  const [narrow, setNarrow] = useState(() => matchMedia(narrowScreen).matches);
  useEffect(() => {
    const query = matchMedia(narrowScreen), apply = () => setNarrow(query.matches);
    apply(); query.addEventListener("change", apply); return () => query.removeEventListener("change", apply);
  }, []);
  return narrow;
}

export function MobileNavigation({ brand, username, tabs, pages, administration, pageInMenu, visit, signingOut, signOutIcon, onSignOut }: {
  brand: ReactNode; username: string; tabs: ReactNode; pages: ReactNode; administration: ReactNode;
  pageInMenu: boolean; visit: number; signingOut: boolean; signOutIcon: ReactNode; onSignOut: () => void;
}) {
  const [open, setOpen] = useState(false);
  const menu = useRef<HTMLDivElement>(null), trigger = useRef<HTMLButtonElement>(null), panelId = useId();
  // A finished sign-out closes it too: a failed one shows its message under the menu.
  useEffect(() => { if (!signingOut) setOpen(false); }, [visit, signingOut]);
  useEffect(() => {
    if (!open) return;
    const outside = (event: PointerEvent) => { if (!menu.current?.contains(event.target as Node)) setOpen(false); };
    // On the document: Safari leaves focus on the page after a click on a button.
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      event.preventDefault(); setOpen(false); trigger.current?.focus();
    };
    document.addEventListener("pointerdown", outside); document.addEventListener("keydown", escape);
    return () => { document.removeEventListener("pointerdown", outside); document.removeEventListener("keydown", escape); };
  }, [open]);
  return <Sidebar className="mobile-bar">
    {brand}
    <SidebarGroup aria-label="Account"><SidebarMenu>{tabs}</SidebarMenu></SidebarGroup>
    <div className="account-menu" ref={menu} onBlur={event => {
      // A tap on plain menu text moves focus nowhere; only a move elsewhere closes.
      if (event.relatedTarget && !event.currentTarget.contains(event.relatedTarget)) setOpen(false);
    }}>
      <button ref={trigger} type="button" className="account-menu-button" aria-label="Account menu" title={username}
        aria-expanded={open} aria-controls={panelId} data-current={pageInMenu || undefined} onClick={() => setOpen(value => !value)}>
        <span aria-hidden="true">{Array.from(username)[0]?.toUpperCase()}</span>
      </button>
      <div id={panelId} hidden={!open} className="account-menu-panel" role="group" aria-label="Signed-in account">
        <p className="account-menu-label">Signed in as <span className="identity">{username}</span></p>
        <SidebarGroup aria-label="Your account"><SidebarMenu>{pages}</SidebarMenu></SidebarGroup>
        {administration && <><p className="account-menu-label" aria-hidden="true">Administration</p>
          <SidebarGroup aria-label="Administration"><SidebarMenu>{administration}</SidebarMenu></SidebarGroup></>}
        <Button className="menu-sign-out" variant="outline" disabled={signingOut} onClick={onSignOut}>
          {signOutIcon}{signingOut ? "Signing out…" : "Sign out"}
        </Button>
      </div>
    </div>
  </Sidebar>;
}
