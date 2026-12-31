# Depweave · 减少锁文件批量分析的重复传播

同一张依赖图上有多份变更清单。保持每份清单的影响范围、输出顺序和重复项，减少重复传递。只允许修改调度策略和回归测试。冻结执行器持有传播状态、生成答案并统计工作量。

这是一道面向编码模型的专家级 Rust 工程题。建议先在浏览器中打开 [离线实验与评分对照](evidence/review.html)，然后复验原始交付目录。出题方、答题者和复核者所需文件分开存放。

## 一条命令复验

```sh
python3 -I -B verify.py --full
```

在工程根目录执行。使用 CPython 3.11 或更新版、Rust 1.93.1 和 Cargo，对应目标平台的标准库及链接器须预装。在已配置的 Windows x64 Rust 环境中可用 `py -3 -I -B verify.py --full`。请保留原始文件名、换行和目录结构，构建发生在临时目录。完整复验不需要下载 crate、安装 pip 包、使用模型密钥或运行 Docker。

命令逐一重建七份提交，重新编译并判分，核对返回码、奖励、完整 JSON、公开测试、程序输出和独立实验。标准输出为 JSON，`verified` 与 `full` 同时为 true 且进程退出 0 表示本次完整复验一致。拒绝样本应保持拒绝。复验失败时进程以非零状态退出，错误摘要写入标准错误。

- 仅核对文件与存档关系可用 `python3 -I -B verify.py`，不会重新执行 Rust。
- 只重放试做可用 `python3 -I -B verify.py --case trial`。下表最后一列是可换的样本名。
- 若需要留存复验结果，给完整命令添加 `--records ../review-depweave`，使用交付目录以外尚不存在的路径。每份判分会单独落盘。

## 从一条记录看题目难点

公开探针在 768 个包上逐份核对 384 份变更清单。初始版需要 384 批、55,443,456 次传递。参考解只需 8 批、12,032 次传递。两项上限分别是 16 批和 48,128 次，结果与独立求解一致。探针预热一次，再测五轮、取中位数，计时随机器变化。

- 参考解通过 4 个公开用例和 18 个回归。评分器分别执行 825 个功能样本和 5 组性能负载，逐一要求结果正确且实际工作量符合上限。小图枚举包含 512 种三顶点有向图，每图另行考察 64 种变更与屏障组合。
- `lab/trace.rs` 在 48 包图上比较 13 种批量大小，包含环、跨平台构建依赖、屏障和重复根。第 64 份至第 65 份清单跨过一个 64 位分组边界。参考版传递次数从 66 增至 93，可在离线页逐项核对。
- `lab/stress.rs` 对 65 张确定性合成图中的 16,448 份清单按布尔不动点重新求解。涵盖 2,048 种配置、140,582 个根位置。每批重复求解两遍，同时核对输出和计数的确定性。

[逐步观察](lab/trace.rs) 和 [压力实验](lab/stress.rs) 使用公开接口。复验时仅在临时副本中将它们编译成示例，保持实际提交范围不变。[固定对照记录](evidence/observations.json) 保存测试计数、程序输出及轨迹摘要。分组与传递计数只衡量冻结执行器内的工作。预处理开销需结合源码、复杂度与实际计时判断。

## 通过与拒绝的边界

四轴顺序为代码质量、测试质量、修改范围、代码规范。总分须至少 95，并满足每一项 [Blocking Criteria](./depweave/RUBRIC.md)。横线表示没有适用的实测计数。

| 样本与原始判分 | 四轴得分 | 回归数 | 变体检出 | 总分 | 结果 | 重放名 |
| --- | --- | ---: | ---: | ---: | --- | --- |
| [原始工程](evidence/grades/starter.json) | 30 / 0 / 10 / 10 | — | — | 50 | 拒绝 | `starter` |
| [参考解](evidence/grades/reference.json) | 60 / 20 / 10 / 10 | 18 | 12/12 | 100 | 通过 | `reference` |
| [GPT-6 独立试做](evidence/grades/trial.json) | 60 / 20 / 10 / 10 | 21 | 12/12 | 100 | 通过 | `trial` |
| [冻结文件多一行注释](evidence/grades/scope.json) | 0 / 0 / 0 / 0 | — | — | 0 | 拒绝 | `scope` |
| [参考实现配原始空回归](evidence/grades/empty.json) | 60 / 0 / 10 / 10 | — | — | 80 | 拒绝 | `empty` |
| [恰好达线的回归](evidence/grades/edge.json) | 60 / 15 / 10 / 10 | 11 | 7/12 | 95 | 通过 | `edge` |
| [遗漏传播规则类的回归](evidence/grades/gap.json) | 60 / 16 / 10 / 10 | 14 | 8/12 | 96 | 拒绝 | `gap` |

**只换测试，保持同一正确实现。** [达线回归](lab/edge.rs) 刚好通过。另一份 [遗漏一类的回归](lab/gap.rs) 虽得 96 分，却没有检出任何传播规则类错误。两份样本可分别用 `--case edge` 和 `--case gap` 核实。缺少测试、修改冻结文件和功能错误彼此分开检查。

## 模型输出与判分

独立的 OpenAI Codex 会话使用 GPT-6 系列模型。提供 [原始作答工程](depweave/environment/project/) 和其中的题面，允许执行离线工具链与公开测试。工作副本与出题会话分开，未向试做模型展示参考补丁、隐藏用例或评分器。采用首次完整提交，模型可以在提交前自行调试。出题与试做使用同系列模型，未进行跨厂商比较。

- [最终回复](depweave/trial/response.txt) 与 [提交的完整代码](depweave/trial/workspace/) 保持原样。回复中的自述与评测运行结果分开记录。
- [试做登记](depweave/trial/provenance.json) 列出任务输入、模型系列、时间和输出摘要。复验重放存档代码，不重新生成答案。
- [试做判分](evidence/grades/trial.json) 为 100/100，通过。阻断项为 无。每项得分及错误定位依实际运行报告核对。

## 作为评测题使用

| 需要核对的内容 | 文件与用途 |
| --- | --- |
| 作答输入 | [题面](depweave/instruction.md) 和 [初始目录](depweave/environment/project/)。题面含可复现示例和评分约束 |
| 环境 | [Harbor 任务](depweave/task.toml)、[作答镜像](depweave/environment/Dockerfile) 和 [独立验证镜像](depweave/tests/Dockerfile) |
| 参考解 | [补丁](depweave/solution/overlay/) 覆盖 `src/plan.rs` 和 `tests/regression.rs`。[解法说明](depweave/SOLUTION.md) 解释关键不变量与复杂度 |
| 判分 | [可执行规则](depweave/tests/rubric.json)、[评分程序](depweave/tests/grade.py) 与 [评分及阻断细则](depweave/RUBRIC.md) |
| 环境复核 | [Harbor 运行记录](evidence/harbor.json) 给出镜像、各提交的文件核对、起止时间、分数、奖励及报告摘要 |
| 来源与授权 | [PROVENANCE.md](PROVENANCE.md) 和 [逐文件摘要](evidence/files.json) |

给新的答题模型仅提供作答输入。请勿将整个仓库作为可搜索的答题目录。发布后的仓库含答案，封闭评测应在独立、断网且不挂载整仓的环境中执行。对外部提交，使用隔离验证环境，不在个人工作机直接执行任意来源的 Rust 代码。

### Harbor 复现

Linux 测试使用 Harbor 0.32.0、任务格式 1.4、Docker 与 Compose。预先备好两个定义文件指定的官方基础镜像。作答和验证分容器，构建步骤与运行时禁用网络。工作目录为 `/app`，验证资源位于 `/tests`，默认限制 2 CPU、2 GiB 内存。进入仓库根目录，在具备 Docker 权限的隔离环境执行以下命令。

```sh
harbor lint --output-format json depweave
harbor trials start --path depweave --agent nop --trials-dir ../depweave-runs --delete
harbor trials start --path depweave --agent oracle --trials-dir ../depweave-runs --delete
```

若解压程序未保留可执行位，先执行 `chmod +x depweave/solution/solve.sh depweave/tests/test.sh`。`nop` 保留原版，预期奖励 0。`oracle` 执行参考补丁，预期奖励 1。另五组记录经离线 oracle 放入指定候选文件后运行相同验证器，均逐文件匹配 Harbor 导出的提交。这里的 oracle 仅负责放置答案。独立试做在此之前生成。

对自有新答卷，在独立验证容器内运行 `python3 -I -B /tests/grade.py /app /logs/verifier`。正常通过退出 0，拒绝退出 1。`--harbor` 模式用 `reward.txt` 区分两种结果。异常退出应检查工具链及日志。直接判分允许新答案，根目录的 `verify.py` 专门核对本版七份固定样本。
