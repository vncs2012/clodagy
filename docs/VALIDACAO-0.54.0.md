# Clodagy 0.54.0 · Colaboração em Equipes

Abra **Equipes → Pessoas** em uma sala de chat ou em um fluxo salvo, como **seu-bugnaldo · Fluxo completo**. A aba fica ao lado de **Quadro**. Escreva um comentário para as pessoas ou [ative o acesso remoto](chat/colaboracao/ativar.png) para criar links individuais.

![Duas pessoas com permissões diferentes na execução de exemplo](chat/colaboracao/pessoas.png)

## Como convidar

1. Confira no título qual sala ou execução será compartilhada. O convidado poderá ver as etapas, o andamento e todos os comentários ainda disponíveis, inclusive os anteriores ao convite.
2. Escolha o nome, a validade de **15 minutos**, **1 hora** ou **8 horas** e a permissão **Somente leitura** ou **Pode comentar**. Clique em **Criar e copiar convite**.
3. Envie o link apenas ao destinatário. Use o link privado pelo Tailscale para outro dispositivo conectado à rede privada. O link local funciona no computador que executa o Clodagy. Se o Tailscale terminar de conectar depois da criação, use **Copiar convite** novamente.
4. Em **Convites ativos**, altere **Permitir comentários** ou use **Revogar**. A página consulta o desktop a cada 2,5 segundos enquanto está conectada. O indicador **Online** identifica acessos nos últimos 12 segundos.

**O link funciona como credencial.** O nome é um rótulo escolhido pelo responsável. Qualquer pessoa com o link assume as permissões dele. O responsável deve manter em segredo o link pessoal de Preferências. O navegador remove a chave de convite do endereço ao abrir a página. Para entrar após recarregar, abra de novo o link completo.

[Leitura no celular](chat/colaboracao/leitura.png) · [Comentários no celular](chat/colaboracao/celular.png) · [Janela estreita em tema claro](chat/colaboracao/compacto-claro.png) · [Página do convidado no computador](chat/colaboracao/convidado.png)

## Duração e privacidade

- Em uma [sala de chat](chat/colaboracao/sala.png), os comentários pertencem à sala e acompanham as rodadas. Em um fluxo do projeto, ficam na execução e vão para o **Histórico** quando ela é substituída. Um novo fluxo na mesma tarefa precisa de outro convite.
- Ao fechar o aplicativo ou desativar o painel, todos os convites perdem a validade, mesmo se o responsável manteve o próprio link fixo. Há um limite de 32 convites ativos por servidor.
- Cada discussão guarda localmente até 100 comentários e 64 KiB de texto, removendo os mais antigos quando necessário. Cada comentário admite até 2.000 caracteres. Revogar o acesso preserva os comentários já publicados.
- Comentários não entram no contexto dos agentes. O convidado não recebe as conversas das CLIs, instruções, arquivos, cartões ou decisões. **Conversa** continua sendo o lugar para pedir algo ao agente. Evite inserir conteúdo privado no título, nos nomes de papéis ou nos comentários.

## Validação de 15 de dezembro de 2026

O teste usou o executável Linux x86-64 de produção em perfis descartáveis, um fluxo salvo e outra sala no mesmo projeto. O navegador foi o Chromium em dois contextos independentes. Foram usados Xvfb, servidor local, CLIs simuladas e um substituto do Tailscale. A conexão entre aparelhos em uma rede Tailscale real não foi exercitada.

| Verificação | Resultado observado |
|---|---|
| Painel desligado e painel com link fixo | Foi possível criar convites nos dois casos. O painel ativado manualmente voltou desligado após reiniciar. |
| Participantes simultâneos | Ana leu o comentário do responsável e a resposta de Bruno. Depois da alteração de permissões, só Ana pôde responder. |
| Revogação | A página de Ana retirou os comentários e o formulário. Bruno manteve a leitura. |
| Isolamento | O convite não abriu o painel pessoal. A API rejeitou a troca de sala ou autor, uma origem externa, ações de execução e comentários sem permissão. A segunda sala conservou sua própria discussão. |
| Persistência | Os comentários reapareceram após reiniciar. As chaves não estavam no arquivo de trabalho. Os convites antigos falharam mesmo com a restauração do link pessoal. Nenhum turno de agente foi criado. |
| Continuação | Os testes com Claude Code e Codex CLI simulados registraram dois envios na sessão original. **+ Nova execução** continuou separado. |
| Compatibilidade | A janela, a navegação e o encerramento funcionaram com glibc 2.35 e bibliotecas X11 do Ubuntu 22.04. |

Passaram os 495 testes Rust, inclusive os marcados como ignorados. Entre eles estão as verificações de expiração simulada, validade ao processar pedidos em fila, troca de execução, limites de texto e arquivamento. Clippy passou em desenvolvimento e produção.

Também passaram 39 cenários gráficos de Equipes, incluindo quadro, autonomia, delegação, validação e retomada. Os testes do painel móvel do responsável cobriram pareamento, acompanhamento de delegação, decisões, lote e espera.

O SHA-256 do executável testado é `1b20e561d5a13363b3504a4a8485fcbe4b2e2fa84d07f2b0e016e71a63127a67`.

## Reprodução no repositório

Com o executável em `target/release/clodagy`, Python 3 com Pillow, Xvfb, xdotool, xclip, Node.js, Playwright e Chromium disponíveis, execute os dois casos em pastas de saída diferentes.

```sh
python3 scripts/validate_team_sharing.py --out /tmp/clodagy-054-fixo
python3 scripts/validate_team_sharing.py --manual --out /tmp/clodagy-054-manual
python3 scripts/validate_team_workspace.py --out /tmp/clodagy-054-equipes
python3 scripts/validate_team_continuation.py --out /tmp/clodagy-054-codex
python3 scripts/validate_team_continuation.py --claude --out /tmp/clodagy-054-claude
```
