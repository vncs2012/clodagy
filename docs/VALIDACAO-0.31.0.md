# Clodagy 0.31.0 · validação Linux

A versão reúne as melhorias de conversa e revisão, a central de pendências e a comparação A/B. A fila permite escolher de uma a oito validações simultâneas e apresenta CPU e memória das execuções acompanhadas. O inspetor aponta arquivos em comum entre worktrees do projeto. As validações A/B registram o checkout ao iniciar e guardam o resultado no disco para recuperá-lo ao reabrir.

## Ambiente

O pacote contém um binário Linux x86-64, compilado com Rust 1.93.1 e dependências fixadas no arquivo de lock. O binário referencia símbolos da glibc 2.43. A interface usa o sistema gráfico local. As conversas usam o executável e a autenticação de cada CLI.

## Ensaios

- **X11.** Os ensaios com CLIs simuladas cobriram fila, sobreposição entre worktrees, recuperação dos resultados A/B e OpenCode via ACP. O binário extraído do pacote passou pelos quatro cenários gráficos do OpenCode.
- **Wayland.** Weston mostrou a criação da janela e a apresentação de quadros em uma sessão Wayland isolada. No LabWC, mouse e teclado abriram uma tarefa e o PTY recebeu entrada, preservando diretório e argumentos. Ambos os compositores usaram renderização por software. [Terminal em Wayland](chat/fase-5/terminal-wayland.png)
- **OpenCode 1.19.6.** O binário instalado negociou ACP v1, abriu uma sessão vazia de teste e retomou seu identificador em um segundo processo. O lançador Snap exigiu recursos indisponíveis neste ambiente. O ensaio chamou diretamente o binário da revisão instalada. A consulta ao perfil disponível encontrou zero credenciais configuradas. O ensaio de resposta real depende de autenticar um perfil no OpenCode.
- **Rust e integração.** Os 167 testes passaram na versão 0.31.0, incluindo os ensaios locais com tmux e ai-memory.

## Pacote local

O arquivo compactado inclui o binário, este relatório, o guia e os recursos de instalação. O manifesto `SHA256SUMS` contém o hash de cada pacote Linux. [Guia de distribuição](../README.md#desenvolvimento-e-distribui%C3%A7%C3%A3o)
