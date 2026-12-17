# Clodagy 0.41.0 · Produtividade nas conversas e equipes

A fase 4 acrescenta a [fila de mensagens](../README.md#fila-de-mensagens), a [conversa lateral](../README.md#conversa-lateral) e as [decisões de equipe em Pendências](../README.md#encontrar-tarefas-e-pendências). As três usam as CLIs locais e a configuração existente. A [continuidade das equipes](VALIDACAO-0.40.0.md) permanece disponível.

## Pedidos para os próximos turnos

![Mensagens editadas e reordenadas, ainda em pausa](chat/produtividade/01-fila.png)

| Ensaio | Resultado observado |
|---|---|
| Guardar, editar e mover duas mensagens | O log da CLI permaneceu vazio até o primeiro envio manual. |
| [Programar os pedidos durante um turno](chat/produtividade/02-agendada.png) | A CLI recebeu três pedidos na mesma sessão, um por vez e na ordem escolhida. O rascunho permaneceu intacto após reiniciar. |
| [Simular falha no primeiro pedido](chat/produtividade/05-reinicio.png) | O segundo pedido não saiu. As duas mensagens continuaram disponíveis após reiniciar. |
| [Encerrar o aplicativo à força durante o envio](chat/produtividade/interrupcao.png) | O registro do envio incerto já estava em disco. O log continuou com um único pedido após a reabertura. |

A fila guarda texto localmente com a tarefa. O Clodagy espera a confirmação de gravação, verifica o perfil e a pasta novamente e usa o mesmo caminho de envio da conversa. A autorização para dar sequência existe somente enquanto o aplicativo está aberto. Se a CLI já tiver executado parte do pedido, recolocá-lo na fila pode repetir seus efeitos.

## Perguntar sem interromper a conversa principal

![Duas sessões simultâneas com o rascunho original preservado](chat/produtividade/07-lateral.png)

Uma CLI simulada manteve o primeiro turno em andamento. A lateral executou a pergunta em uma segunda sessão na mesma pasta. O registro do segundo pedido continha apenas a pergunta, o título da seção de contexto e o trecho selecionado. A sugestão só apareceu no [rascunho principal](chat/produtividade/08-rascunho.png) após o clique, com o texto anterior preservado e sem terceiro envio.

Em outro ensaio, a [prévia de um evento de arquivo](chat/produtividade/15-trecho.png) foi [editada antes da confirmação](chat/produtividade/16-editado.png). A CLI recebeu apenas a versão revisada. Cada pergunta lateral usa um turno próprio, pode consumir cota e compartilha o acesso da CLI aos arquivos do projeto. Os testes não mediram custo real.

## Decisões das equipes

O [plano](chat/produtividade/09-plano.png) apareceu com três etapas aguardando confirmação. Abrir o plano não executou nenhuma delas. Após o início manual, a [liberação do QA](chat/produtividade/10-liberacao.png) foi aberta pelo atalho **Ctrl+Alt+D**. A execução do QA exigiu o clique em **Liberar etapa**.

![Busca por QA e filtro de decisões de equipes](chat/produtividade/12-parecer.png)

Com um parecer incompleto, a Entrega permaneceu bloqueada. A busca por QA abriu a [etapa de decisão](chat/produtividade/13-evidencia.png) sem alterar o resultado. Em um barramento D-Bus privado, um serviço de notificações simulado recebeu o segundo aviso com o identificador do primeiro. A ação **Abrir equipe** levou ao [parecer pendente](chat/produtividade/17-dbus.png) sem disparar outro turno. A apresentação dos avisos depende do ambiente gráfico instalado.

## Reprodução

Os seis cenários do roteiro de produtividade usam Xvfb, xdotool, Python 3 com Pillow e Git. Cada execução cria uma pasta temporária com seu próprio perfil e um substituto da CLI Codex.

```sh
cargo fmt --all -- --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo test --release --locked -- --include-ignored
cargo build --release --locked
python3 scripts/validate_productivity.py --binary target/release/clodagy --out /tmp/clodagy-produtividade
```

## Verificações da versão

- Passaram 312 testes em Rust, a formatação, o Clippy e o Ruff nos scripts alterados.
- Passaram 40 cenários em X11 virtual. Eles cobriram os seis cenários de produtividade, o serviço de avisos simulado, navegação nos dois temas, delegação, modelos, fila de validações, pipelines, concorrência, aceite, receitas, conhecimento GALES, retomada e memória por papel. Um ensaio de delegação ultrapassou o tempo limite durante a execução em paralelo e passou ao ser repetido isoladamente.
- A importação da seu-bugnaldo foi testada com uma CLI simulada. Na importação assistida, o Claude Code instalado usou um provedor de teste na própria máquina. Nenhuma tarefa foi enviada ao GitLab ou a um provedor externo.
- O ai-memory local e a alternativa pelo histórico foram exercitados com dados fictícios. Os 42 arquivos conferidos dos scripts da seu-bugnaldo mantiveram seus hashes SHA-256.
- O binário Linux x86-64 foi testado com as bibliotecas do Ubuntu 22.04. A versão máxima de símbolo requerida é GLIBC_2.35. SHA-256 `448c36c50f7ed9a0035a3dab2771775257de44ea7944f0876b205702ea4ef905`.
