# Clodagy 0.43.0 · Eficiência das equipes

A fase 6 adiciona [consumo e limites de equipes](../README.md#consumo-e-limites-de-equipes) ao Chat de equipe e ao fluxo tradicional. Os ensaios usaram perfis temporários, repositórios descartáveis e CLIs simuladas. As porcentagens, os horários de renovação e os tokens das capturas são dados de teste.

![Etapa seguinte em pausa após atingir o teto de tokens](chat/eficiencia/tokens.png)

## Sete novos cenários

| Cenário | Resultado observado |
|---|---|
| [Uma vaga entre dois projetos](chat/eficiencia/vaga.png) | A segunda equipe aguardou sem criar uma tarefa. Após a liberação da vaga, recebeu um único envio. |
| Teto de 90 tokens | A primeira etapa informou 100 tokens ao terminar. A revisão ficou em pausa sem abrir uma conversa e sem receber instruções. |
| [Uma rodada](chat/eficiencia/rodadas.png) | Após uma interrupção, o limite de uma rodada bloqueou a retomada. Com duas, a opção voltou sem alterar o histórico ou enviar trabalho. |
| [Uma correção](chat/eficiencia/correcoes.png) | Após uma nova reprovação com motivo diferente, o limite impediu outra correção. Com duas permitidas, a opção voltou. O registro preservou as três medições anteriores, duas rodadas e uma correção. |
| [Alerta com 95% de uso](chat/eficiencia/limites.png) | O sinal da CLI pausou a revisão antes de qualquer consulta manual. A leitura posterior de 11% permitiu [revisar a retomada](chat/eficiencia/retomada.png). Só a revisão foi enviada após a confirmação. |
| [Cota esgotada](chat/eficiencia/esgotada.png) | A CLI interrompeu Cadastro. Depois da renovação e da confirmação, a equipe refez Cadastro e iniciou Revisão. A retomada manteve os 130 tokens da primeira tentativa e não gastou uma correção. |
| [Reabertura com a etapa em pausa](chat/eficiencia/reinicio.png) | O limite salvo e a causa da pausa sobreviveram ao reinício. Sem leitura atual, foi preciso confirmar a disponibilidade do perfil e autorizar a retomada. A etapa concluída não foi repetida. |

Os limites atuam entre envios. A soma depende das medições que a CLI publica. Turnos que já começaram podem ultrapassar o teto. Esses ensaios não medem economia financeira ou de tokens com contas reais. Também não verificam a disponibilidade de cota de uma assinatura específica.

## Verificações da versão

- Passaram 343 testes em Rust, incluindo os de integração. A formatação, o Clippy e o Ruff nos três novos scripts passaram.
- A regressão gráfica cobriu navegação, fila, delegações, modelos, equipes, pareceres, receitas, memória, conhecimento, importação, correções, retomadas, conversa lateral, worktrees e Mosaico. Os sete cenários acima complementam essa regressão.
- Os 42 arquivos verificados dos scripts da seu-bugnaldo mantiveram os hashes SHA-256.
- O executável Linux x86-64 abriu em uma raiz de teste do Ubuntu 22.04. A versão mais recente de símbolo exigida é GLIBC_2.35. SHA-256 do executável testado em Xvfb `70e04f34519f4c21fc8237d01a500a54c28f13537b4d77e459223ce49d432d81`.

## Reprodução

Na raiz do projeto, use Rust, Python 3.11 ou posterior com Pillow, Git, Xvfb e xdotool. Os testes de terminal exigem PTY e tmux. Os três scripts iniciam as próprias telas virtuais e aceitam `--binary` para testar outro executável.

```sh
cargo fmt --all -- --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo test --release --locked -- --include-ignored
cargo build --release --locked
ruff check scripts/validate_team_capacity.py scripts/validate_team_budget.py scripts/validate_team_quota.py
python3 scripts/validate_team_capacity.py --out /tmp/clodagy-capacidade
python3 scripts/validate_team_budget.py --out /tmp/clodagy-orcamento
python3 scripts/validate_team_quota.py --out /tmp/clodagy-cota
```
