# Clodagy 0.55.0 · Etapas locais e remotas

Em **Equipes → Máquinas**, registre o destino SSH de cada projeto. Ao revisar uma rodada, escolha o computador de cada etapa. O Clodagy acompanha as respostas e as aprovações pelo desktop.

[Cadastro e teste da conexão](chat/maquinas/cadastro.png) · [Rodada com dois destinos](chat/maquinas/rodada.png) · [Continuação na mesma máquina](chat/maquinas/continuacao.png)

## Verificações de 15 de dezembro de 2026

- Cadastrei um destino pela interface, fechei o aplicativo e confirmei que o destino continuava cadastrado. O cadastro e a reabertura não iniciaram conexões. O teste explícito verificou a pasta, o executável e o arquivo da skill sem abrir uma conversa.
- Nas simulações de Codex e Claude Code, o processo iniciou na pasta remota. A instrução usou o caminho remoto do `SKILL.md`. Duas continuações, uma delas após reiniciar o aplicativo, mantiveram o identificador nativo da conversa. Remover o destino preservou o histórico e bloqueou o próximo envio.
- Na rodada mista, a pesquisa terminou no destino SSH antes de a entrega local começar. A segunda etapa recebeu o resultado da primeira com o compartilhamento ativado. Na sala de equipe, uma menção direta aguardou confirmação no desktop.
- Com o SSH indisponível, a etapa registrou uma falha. A CLI local não foi iniciada. O cliente OpenSSH instalado aceitou as opções em modo de inspeção, sem conexão.
- Passaram 504 testes Rust, o Clippy em desenvolvimento e produção e a verificação do script com Ruff. Testei a janela e os atalhos com as bibliotecas do Ubuntu 22.04. O executável para Linux x86-64 requer símbolos até GLIBC_2.35.
- Também passaram os cenários de continuação da 0.54.1, navegação por abas, delegação, dependências, parecer, receita de validação, correção, quadro, autonomia, referências, convites e painel móvel.

O SHA-256 do executável testado é `5fcc96f733099a7aef74a3973d22457a24cafbb3664e8092a9fef430fe9d4851`.

## Limites

Os testes de interface usaram Xvfb, perfis descartáveis e substitutos de SSH e das CLIs. O teste executou o comando de inicialização em um shell local com pastas distintas e nomes com espaços. Não houve acesso a outro computador, autenticação em provedores ou alteração em projetos reais.

O operador prepara o repositório, o acesso SSH e a autenticação da CLI em cada destino. Arquivos e branches não são sincronizados. O histórico registra o destino usado. Uma nova execução requer nova revisão das máquinas. [Veja os pré-requisitos e as restrições da rodada](../README.md#executar-etapas-em-outras-máquinas-por-ssh).

## Reprodução

Na raiz do projeto, use o executável em `target/release/clodagy`, Python 3, Pillow, Xvfb e xdotool.

```sh
python3 scripts/validate_team_machines.py --register --out /tmp/clodagy-055-cadastro
python3 scripts/validate_team_machines.py --out /tmp/clodagy-055-codex
python3 scripts/validate_team_machines.py --claude --out /tmp/clodagy-055-claude
python3 scripts/validate_team_machines.py --mixed --out /tmp/clodagy-055-mista
python3 scripts/validate_team_machines.py --room --out /tmp/clodagy-055-sala
python3 scripts/validate_team_machines.py --failure --out /tmp/clodagy-055-falha
```
