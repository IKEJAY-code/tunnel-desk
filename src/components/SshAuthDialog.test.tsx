import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "../i18n";
import { useAppStore } from "../store";
import type { AuthRequest } from "../types";
import { SshAuthDialog } from "./SshAuthDialog";

const passwordRequest: AuthRequest = {
  id: "11111111-1111-4111-8111-111111111111",
  tunnelId: "22222222-2222-4222-8222-222222222222",
  tunnelName: "开发服务器",
  kind: "password",
  prompt: "demo@example.com's password:",
  sequence: 1,
  canRemember: true,
};

describe("SshAuthDialog", () => {
  const respondSshAuth = vi.fn().mockResolvedValue(undefined);
  const cancelSshAuth = vi.fn().mockResolvedValue(undefined);

  beforeEach(async () => {
    await i18n.changeLanguage("zhCn");
    respondSshAuth.mockClear();
    cancelSshAuth.mockClear();
    useAppStore.setState({
      authRequests: [passwordRequest],
      respondSshAuth,
      cancelSshAuth,
      toasts: [],
    });
  });

  afterEach(cleanup);

  it("masks a reusable password and clears it after submit", async () => {
    render(<SshAuthDialog />);
    const input = screen.getByLabelText("SSH 密码");
    expect(input).toHaveAttribute("type", "password");

    fireEvent.change(input, { target: { value: "fixture-secret" } });
    fireEvent.click(screen.getByRole("button", { name: "提交" }));

    await waitFor(() =>
      expect(respondSshAuth).toHaveBeenCalledWith(
        passwordRequest.id,
        "fixture-secret",
        true,
      ),
    );
    expect(input).toHaveValue("");
  });

  it("does not offer remember for a verification code", () => {
    useAppStore.setState({
      authRequests: [
        {
          ...passwordRequest,
          kind: "verificationCode",
          prompt: "Verification code:",
          canRemember: false,
        },
      ],
    });

    render(<SshAuthDialog />);

    expect(screen.getByLabelText("验证码")).toHaveAttribute("type", "text");
    expect(screen.queryByText("在本次运行期间记住")).not.toBeInTheDocument();
  });

  it("renders accept and reject controls for host confirmation", () => {
    useAppStore.setState({
      authRequests: [
        {
          ...passwordRequest,
          kind: "hostConfirmation",
          prompt: "The authenticity of host cannot be established.",
          canRemember: false,
        },
      ],
    });

    render(<SshAuthDialog />);

    expect(screen.queryByRole("textbox")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "接受主机密钥" })).toBeVisible();
    expect(screen.getByRole("button", { name: "拒绝主机密钥" })).toBeVisible();
  });

  it("shows only the next queued request after the first resolves", () => {
    const second = {
      ...passwordRequest,
      id: "33333333-3333-4333-8333-333333333333",
      tunnelName: "目标服务器",
      sequence: 2,
    };
    useAppStore.setState({ authRequests: [passwordRequest, second] });
    const { rerender } = render(<SshAuthDialog />);
    expect(screen.getByText("开发服务器")).toBeVisible();

    useAppStore.setState({ authRequests: [second] });
    rerender(<SshAuthDialog />);

    expect(screen.queryByText("开发服务器")).not.toBeInTheDocument();
    expect(screen.getByText("目标服务器")).toBeVisible();
  });
});
