"""Exercise the installed Rustata kernel with an independent Jupyter client."""

from tempfile import TemporaryDirectory

from jupyter_client import KernelManager


def cell(client, code, status="ok", **kwargs):
    output = []
    reply = client.execute_interactive(
        code, output_hook=output.append, timeout=30, **kwargs
    )["content"]
    assert reply["status"] == status, (reply, output)
    return output


def check(client, kernel):
    client.wait_for_ready(timeout=30)
    cell(client, "set obs 20\ngen score = _n\nlocal n = _N")
    output = cell(client, "display `n'\nscatter score score")
    streams = [m["content"]["text"] for m in output if m["msg_type"] == "stream"]
    assert "".join(streams).strip() == "20", output
    plots = [m["content"]["data"] for m in output if m["msg_type"] == "display_data"]
    assert len(plots) == 1 and "<svg" in plots[0]["image/svg+xml"], plots
    assert set(plots[0]) == {"image/svg+xml"}

    cell(client, "gen noise = mod(_n, 3)")
    models = cell(client, 'regress score noise, level(90)\ndisplay "between"\nregress score noise if score < 15, robust')
    assert not any(m["msg_type"] == "display_data" for m in models)
    text = "".join(m["content"]["text"] for m in models if m["msg_type"] == "stream")
    first, second = text.split("between")
    assert first.count("Number of obs") == second.count("Number of obs") == 1
    assert "20" in first.splitlines()[0] and "90%" in first
    assert "14" in second.strip().splitlines()[0] and "Robust" in second
    cell(client, "assert e(N) == 14")

    completion = client.complete("list sco", reply=True, timeout=10)["content"]
    assert completion["matches"] == ["score"], completion
    assert completion["cursor_start"] == 5, completion
    output = cell(client, "confirm variable absent", "error")
    assert any(m["content"].get("ename") == "r(111)" for m in output), output
    cell(client, "capture confirm variable absent\nassert _rc == 111")
    output = cell(client, "display 777", silent=True)
    assert all(m["msg_type"] == "status" for m in output), output

    # Wait until the loop is running before requesting an interrupt.
    msg_id = client.execute("forvalues i = 1/10000000 {\n    display `i'\n}")
    while True:
        msg = client.get_iopub_msg(timeout=10)
        if msg["parent_header"].get("msg_id") == msg_id and msg["msg_type"] == "stream":
            break
        assert msg["msg_type"] != "error", msg
    queued = client.execute("clear all")
    kernel.interrupt_kernel()
    reply = client.get_shell_msg(timeout=15)
    assert reply["parent_header"]["msg_id"] == msg_id, reply
    assert reply["content"]["ename"] == "KeyboardInterrupt", reply
    aborted = client.get_shell_msg(timeout=10)
    assert aborted["parent_header"]["msg_id"] == queued, aborted
    assert aborted["content"]["status"] == "aborted", aborted
    cell(client, "assert score == _n")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        kernel = KernelManager(kernel_name="rustata")
        kernel.start_kernel(cwd=directory)
        client = kernel.client()
        client.start_channels()
        try:
            check(client, kernel)
        finally:
            client.stop_channels()
            kernel.shutdown_kernel()
            del client
    print("Rustata Jupyter smoke test passed")
