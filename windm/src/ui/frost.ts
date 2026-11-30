// Frosted pop-ups (menus, drop-down lists) that stay frosted while they fade (launch review M8; #114, #119, #123, #126).
// Animate UI's content puts the blur on a ::before of the pop-up and fills it at 70 %. The pop-up fades with opacity,
// and a fading parent cuts its ::before off from the page, so the list looked see-through until the fade ended. These
// classes (merged over Animate UI's with tailwind-merge, so the copied files stay as shipped) put the blur and the
// opaque WinDM frost on the pop-up itself and switch the ::before blur off.
export const FROST = "bg-popover backdrop-blur-2xl backdrop-saturate-150 before:backdrop-blur-none before:backdrop-saturate-100";
