import logo from "../assets/logo.svg";

export function GhostMark({
  size = 40,
  float = false,
}: {
  size?: number;
  float?: boolean;
}) {
  return (
    <img
      src={logo}
      width={size}
      height={size}
      alt=""
      className={`shrink-0 ${float ? "ghost-float" : ""}`}
    />
  );
}
