# Clodagy 0.40.0 · Continuidade das equipes

Na fase 3, **Histórico** reúne a execução atual e os resultados das 24 rodadas anteriores. Cada chat mantém o seu histórico. Os fluxos tradicionais usam o histórico do projeto. Veja o [guia de retomada](../README.md#histórico-e-retomada) e a [consulta de memória por papel](../README.md#memória-por-papel).

![Rodada interrompida e retomada concluída depois de reiniciar o Clodagy](chat/equipes-continuidade/historico.png)

## Retomada supervisionada

O teste de chat usou uma equipe de implementação, QA e entrega. O primeiro turno alterou o cadastro em um repositório Git temporário. O aplicativo foi encerrado enquanto o QA aguardava liberação.

| Ação | Resultado observado |
|---|---|
| Reabrir a equipe | A implementação continuou concluída. QA e entrega ficaram interrompidos. O log ainda tinha um único pedido. |
| [Revisar a retomada](chat/equipes-continuidade/retomada.png) e descartar | Nenhuma nova tarefa ou mensagem. O registro original permaneceu intacto. |
| [Mudar o commit durante a prévia](chat/equipes-continuidade/versao.png) | O aplicativo recusou o envio. Foi necessário reabrir a prévia para confirmar a nova versão. |
| Confirmar e liberar o QA | O QA esperou nova liberação manual. QA e entrega usaram duas conversas novas. A entrega só ocorreu após o parecer favorável no commit revisado. |
| Reiniciar novamente | O histórico manteve as duas rodadas. Houve três pedidos no total, um por papel. |
| [Retomar uma correção no fluxo tradicional](chat/equipes-continuidade/classico.png) | As tentativas anteriores continuaram disponíveis. A liberação manual, o novo parecer e a receita local na mesma versão precederam a entrega. |

A retomada depende do plano e da identificação da pasta registrados desde a versão 0.40.0. Só a última rodada pode ser retomada. Uma mudança de pasta requer uma nova execução. A verificação da versão Git ocorre em pontos específicos e não impede edições concorrentes. Sem Git, a revisão dos arquivos é manual. Etapas parcialmente executadas podem deixar alterações na pasta. Confira-as antes de repetir o pedido.

## Memória e consumo

Em um perfil temporário, o [ai-memory local](chat/equipes-continuidade/memoria.png) recuperou a conversa do QA. O mesmo ensaio passou com o [histórico local](chat/equipes-continuidade/local.png) e o ai-memory desabilitado. A segunda rodada recebeu o trecho editado de 44 caracteres apenas no pedido de QA. A evidência anterior não foi reenviada. Nenhum agente adicional foi acionado pela consulta.

O escopo considera o projeto e os nomes exatos da equipe e do papel. O catálogo de tarefas exclui sessões em andamento, sem vínculo ou de outro papel. A prévia mostra até 12.000 caracteres e aceita um trecho editável de até 2.000. A consulta está desativada nas conversas sem projeto. Aprendizados podem ser compartilhados no projeto ou restritos à equipe e ao papel de origem.

Os testes de correção reproduziram os [volumes da versão anterior](VALIDACAO-0.39.0.md#volume-de-texto). O cenário de retomada evitou uma nova chamada à implementação. A economia efetiva em tokens ou dinheiro depende da CLI, das respostas e do cache. Não houve medição de custos reais.

## Reprodução dos novos ensaios

Requer Rust, Git, Python 3, Pillow, Xvfb e xdotool. O ensaio de memória sem a opção `--local` também usa o executável ai-memory instalado na máquina.

```sh
cargo fmt --all --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo test --release --locked -- --include-ignored
cargo build --release --locked
python3 scripts/validate_team_resume.py --binary target/release/clodagy
python3 scripts/validate_team_repair_flow.py --resume --binary target/release/clodagy
python3 scripts/validate_team_memory.py --binary target/release/clodagy
python3 scripts/validate_team_memory.py --local --binary target/release/clodagy
```

## Verificações da versão

- Passaram 297 testes em Rust. Um novo teste confirma que vincular uma conversa sem projeto transfere somente os registros da família escolhida e preserva a execução do destino. A verificação Git também cobre arquivos regravados com conteúdo idêntico, preservação do índice e alterações reais em arquivos rastreados e novos.
- Passaram 37 cenários gráficos em X11 virtual. Quatro cobriram a fase 3, seis cobriram correções e volume de texto, doze cobriram aceite, conhecimento e chat, três cobriram importação e doze verificaram regressões. Formatação, Clippy e Ruff passaram.
- A comparação SHA-256 confirmou que os 42 arquivos verificados de scripts da seu-bugnaldo permaneceram intactos. A importação de uma equipe não ativa automaticamente os scripts da skill.
- O executável Linux x86-64 foi verificado com as bibliotecas do Ubuntu 22.04. A maior versão de símbolo requerida é GLIBC_2.35. SHA-256 `5a16683abae3f79cd3883f45dc2d62f98d4b8ab24c45d1089b4fbf28f43402fb`.

Os testes usaram dados fictícios e CLIs de agentes simuladas, exceto pela importação assistida com o Claude Code instalado e um provedor simulado na própria máquina. Foram usados o ai-memory, o Git e comandos locais reais. Não enviamos tarefas a provedores externos nem ao GitLab.
